# git-recall

`git-recall` collects relevant commit messages, `refs/notes/commits` context,
recorded user prompts, and model authorship for an agent in one command. It is
standalone: it uses Git and optional local OpenCode session data, with no
git-flow workflow or memory server required. It never changes branch history,
`refs/notes/commits`, the index, or the working tree. When enabled, it may
record missing provenance in the local-only `refs/notes/prompts` and
`refs/notes/authorship` refs described below.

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
git recall --commit 084f5fe --prompts --authorship --full
git recall completions bash
```

## Query behavior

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

Records are ordered newest-first by the latest of the commit time and its note
update time (`updated_at` in JSON), with explicit UTC timestamps in text output.

## Prompts and model authorship

Plain recall includes user prompts when `gitflow.prompts.enabled` is `true`
(the default) and model authorship when `gitflow.authorship.mode` is `notes`
(the default) or `coauthor`. The settings use normal Git configuration, with a
shared `.gitflow` file fallback, and match the git-flow-ai configuration keys so
either tool can use the same repository provenance.

- Prompt records live in local-only `refs/notes/prompts`. When recording is
  enabled, plain recall or `--prompts` lazily records missing prompts from
  OpenCode's local SQLite database for the reported commits. Prompt text is
  stored complete with a small set of high-confidence secret patterns masked as
  `[redacted]`; display is capped at 4 KiB per prompt, and
  `--commit <rev> --prompts --full` lifts that cap. A commit with no recorded
  prompts omits the field.
- Model authorship in `notes` mode lives in local-only
  `refs/notes/authorship`, and plain recall or `--authorship` lazily records
  missing models from the matched OpenCode session. Release version-bump
  commits (`build: bump version to ...`) are skipped.
- In `coauthor` mode, recall reads public
  `Co-authored-by: provider/model <provider.model@models.invalid>` trailers
  without writing authorship notes; the trailer is shown as a `model:` line and
  stripped from body evidence.
- With `gitflow.prompts.enabled=false`, plain recall omits prompts and stops
  deriving them. With `gitflow.authorship.mode=none`, plain recall omits model
  authorship and stops deriving it. Either way, explicit `--prompts` or
  `--authorship` still reads already-stored notes or trailers without deriving
  new records.
- `git-recall` never fetches or pushes the provenance refs automatically.
  Ordinary Git can publish or retrieve them explicitly if desired. Recall never
  writes them for a bare repository.

## Output and evidence

The default text output is compact. `--format json` returns commit IDs,
matched-by provenance, reachability, timestamps (`timestamp` and `updated_at`),
evidence source and kind, changed paths, prompts, models, and coverage.
Evidence sources distinguish `commit/context`, `body/<kind>`, `note/<kind>`,
`note/context`, and `review/context`. Review sections marked with
`<!-- git-flow:review -->` in a note stay separate from planning kinds, so
review findings are not interpreted as labelled intent or decisions, while
`--search` still matches their text.

`--max-bytes` defaults to 12,000 bytes (`0` disables the budget); it keeps
newer records, evidence blocks, prompts, and models before older ones, omits
whole records or blocks rather than splitting a paragraph, and reports omitted
counts and the active budget. `--limit` separately bounds commit records and
reports how many were omitted. Without either truncation, results are not
silently cut.
