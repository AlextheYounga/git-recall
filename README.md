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
git recall --path src/auth/session.rs
git recall --path src/auth/session.rs --locality nearest --kind rejected
git recall --path src/auth/session.rs --locality directory --kind constraint
git recall --changed --locality nearest
git recall --path src/auth.rs --scope auth --kind rejected --kind constraint
git recall --search "refresh token" --format json
git recall --commit 084f5fe --full
git recall completions bash
```

Paths and scopes are a union of candidates; `--kind` and `--search` filter the
resulting evidence. Paths are resolved relative to the caller and searched as
repository-relative paths. Each `--path` is resolved independently. File paths
follow renames, including deleted files; directory paths search recursively but
do not follow directory renames.

`--locality` selects how far a path query widens:

- `exact` (default): only the requested path.
- `nearest`: the path and its immediate containing directory.
- `directory`: the path and every ancestor directory below the repository root.

Neither widening mode adds the repository root, and a new file with no history
never falls back to a repository-wide result. `--changed` uses the same path
semantics.

Match reasons identify locality explicitly: `file:<path>`, `directory:<path>`,
`ancestor-directory:<dir>`, `changed:file:<path>`, and so on. Matching a commit
does not mean every evidence paragraph applies to that path; the paragraph and
its source stay visible for the agent to judge. Each commit also reports
`reachability`: `current_branch`, `other_refs`, `both`, or `unreferenced`.

Scope matching checks conventional-commit scopes, legacy scoped context labels,
and paths containing the scope term. Without any selector or filter, the
command reports the current branch's commits after its branch-note anchor, or
up to its latest 20 first-parent commits when no anchor exists. A filter without
a selector searches all available refs. The JSON coverage object states the
branch window and the locality levels searched for each path.

The default text output is compact. `--format json` returns commit IDs,
matched-by provenance, reachability, evidence source and kind, changed paths,
and coverage. `--max-bytes` defaults to 12,000 bytes (`0` disables the budget);
it keeps direct matches before broader context, omits whole records or evidence
blocks rather than splitting a paragraph, and reports omitted counts and the
active budget. `--limit` separately bounds commit records and reports the number
omitted. Without either truncation, results are not silently cut.
