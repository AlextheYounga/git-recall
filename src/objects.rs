use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use anyhow::{Context, Result, bail};

pub(crate) struct GitObject {
    pub kind: String,
    pub contents: Vec<u8>,
}

/// A persistent `git cat-file --batch` process. Requests and responses are
/// alternated so neither pipe can fill while the other side is blocked.
pub(crate) struct BatchedObjects {
    child: Child,
    stdin: ChildStdin,
    reader: BufReader<ChildStdout>,
}

impl BatchedObjects {
    pub fn spawn(directory: &Path) -> Result<Self> {
        let mut child = Command::new("git")
            .args(["cat-file", "--batch"])
            .current_dir(directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("could not run git cat-file")?;
        let stdin = child
            .stdin
            .take()
            .context("git cat-file did not provide stdin")?;
        let stdout = child
            .stdout
            .take()
            .context("git cat-file did not provide stdout")?;
        Ok(Self {
            child,
            stdin,
            reader: BufReader::new(stdout),
        })
    }

    pub fn read(&mut self, id: &str) -> Result<GitObject> {
        writeln!(self.stdin, "{id}").context("could not write to git cat-file")?;
        self.stdin
            .flush()
            .context("could not flush git cat-file input")?;

        let mut header = String::new();
        let bytes = self
            .reader
            .read_line(&mut header)
            .context("could not read git cat-file header")?;
        if bytes == 0 {
            bail!("git cat-file closed before returning {id}");
        }
        let mut fields = header.split_whitespace();
        let _object = fields.next();
        let object_type = fields.next();
        let size = fields.next();
        if object_type == Some("missing") {
            bail!("git could not find object {id}");
        }
        let (Some(object_type), Some(size)) = (object_type, size) else {
            bail!("git returned an invalid object header for {id}");
        };
        let size = size
            .parse::<usize>()
            .with_context(|| format!("invalid object size for {id}"))?;
        let mut contents = vec![0; size];
        self.reader
            .read_exact(&mut contents)
            .context("could not read git cat-file object")?;
        let mut terminator = [0; 1];
        self.reader
            .read_exact(&mut terminator)
            .context("could not read git cat-file terminator")?;
        if terminator[0] != b'\n' {
            bail!("git returned an invalid object terminator for {id}");
        }
        Ok(GitObject {
            kind: object_type.to_owned(),
            contents,
        })
    }
}

impl Drop for BatchedObjects {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
