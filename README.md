# git-recall

`git-recall` collects relevant commit messages and `refs/notes/commits` context
for an agent in one command. It is read-only: it does not change refs, notes,
the index, or the working tree.

Build and install it onto `PATH`:

```sh
cargo install --path .
git recall
```

Git discovers the `git-recall` executable as the `git recall` subcommand; no
Git alias configuration is required.

Examples:

```sh
git recall --path src/auth.rs --scope auth --kind rejected --kind constraint
git recall --search "refresh token" --format json
git recall --changed
git recall --commit 084f5fe --full
git recall completions bash
```

Paths and scopes are a union of candidates; `--kind` and `--search` filter the
resulting evidence. Path queries follow file renames. Scope matching checks
conventional-commit scopes, legacy scoped context labels, and paths containing
the scope term. Without any selector or filter, the command reports the current
branch's commits after its branch-note anchor, or up to its latest 20
first-parent commits when no anchor exists. A filter without a selector searches
all available refs. The JSON coverage object states the branch window.

The default text output is compact. `--format json` returns commit IDs,
matched-by provenance, evidence source and kind, changed paths, and search
coverage. `--limit` explicitly bounds returned commit records and reports the
number omitted; it limits records, not characters. Without it, results are not
silently truncated.
