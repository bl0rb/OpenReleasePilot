**English** · [Deutsch](README.de.md)

<img src="desktop/assets/icon.svg" width="96" alt="OpenReleasePilot icon">

# OpenReleasePilot

Two desktop apps in one repository, sharing the Rust library `desktop/core`:

- **OpenReleasePilot** looks after the repositories you choose on GitHub and GitLab. Claude Code does the
  work and you make the decisions: it reads their state, reviews and merges pull and merge requests, cleans
  up merged branches, tags releases (patch, minor or major) and waits for the published release, and keeps
  a README, other documentation or a wiki up to date. Everything that changes something on GitHub, GitLab
  or in a wiki is first shown as a concrete proposal and only carried out after your approval.
- **OpenFTPUpload** uploads finished local folders to web servers by SFTP (see
  [OpenFTPUpload](#openftpupload)). It uses no Claude, builds nothing and runs no Git. Despite the name it
  speaks neither FTP nor FTPS.

The two apps are independent; install the one you need.

## OpenReleasePilot

OpenReleasePilot has two areas, switched in the sidebar, and its settings under **Einstellungen**
(settings) at the bottom of it:

| Area | What it is for |
|---|---|
| **Repositories** (start view) | the managed repositories with their health, open jobs and the decisions they wait for; select repositories and start a care job |
| **Aufträge** (jobs) | every care job: its steps, plans, proposals with their diffs, results and log; running, waiting and earlier ones |

Each view has at most one main action at its top right; refreshing (↻) and opening a page (↗) are
icons next to it, rarer and irreversible actions are in the ⋯ menu. Cards open with a click.

While the app runs, an icon in the menu bar shows how things stand: how many repositories are blocked,
need attention or are fine, the affected repositories with their main reason, the open jobs and whether a
new version is available. The number next to the icon is the decisions waiting for you. Clicking a
repository or job opens it in the window; **Status aktualisieren** reads all repositories again. The icon
only shows what the app already knows and reads nothing by itself.
Closing the window does not quit the app: it stays in the menu bar (without a Dock icon) and running jobs
go on. It quits with **OpenReleasePilot beenden** in that menu or ⌘Q.

## Getting started

The app starts with **Repositories auswählen**: it lists the local Git clones in your repo folder
whose origin is on GitHub, and you tick the ones it should look after; their local clone is filled in
right away. Nothing else is needed: no website, no SFTP access, no release. A read-only status check
works without Claude; a care job needs Claude Code and the signed-in GitHub CLI, a README job
additionally only Git access to the repository.

## Managed repositories

The app keeps its own list of repositories (identity: `owner/name`, case-insensitive, and GitHub's id).
Each can be turned off (stays readable, no job takes it) or taken out of the list; that deletes
nothing, neither on GitHub nor the local clone nor any website configuration. In the repository's
**Verwaltung** section:

- **Local clone** (optional): only used for cleaning up local branches and for Claude's look at the
  code during a pull request review. Status and pull request care work without one.
- **Release rule**: whether the app may tag the next version, with which tag prefix (`v` for
  `v1.2.3`, empty for `1.2.3`), and whether a workflow of the repository publishes a GitHub release for
  each tag. Without a rule the app never tags; it does not guess a versioning scheme.
- **Veröffentlicht durch** (released by, GitHub only): for a repository whose release another managed
  repository's tag produces, with the same tag, e.g. a public repository a private one exports to. Such a
  repository has no release rule of its own: the app never tags it. A job that tags the source repository
  brings it along (see [Release chains](#release-chains)). One step only: the source has a release rule
  and is not released by another repository itself.

If the local clone contains `.openreleasepilot/site.json` (or the older `.openftpupdater/site.json`), the
repository is shown as **Website-Projekt** (website project). It is cared for like any other; the app does
not update or publish websites.

## Repository status

**Status aktualisieren** (↻ at the top right) reads GitHub only: no Claude, no cost, no write, no `git fetch`. It runs when
the area is first opened and on request, never in the background; a failed read keeps the older state
but marks it as old, and data older than five minutes is shown as old. Without a `gh` login public
repositories can still be read (GitHub then allows 60 requests per hour; a repository needs about eight).

| State | When |
|---|---|
| **Blockiert** | the default branch's CI failed, or the repository cannot be read (GitHub answers 404 or refuses access; a 404 can also mean private without access) |
| **Aufmerksamkeit nötig** | open Dependabot pull requests, commits since the last release or tag, the repository it is released by has a newer version than its own newest release (a failed or running export), or (after the detail view read them) pull requests with conflicts or failed CI |
| **Unbekannt** | nothing of the above, but required facts are missing, incomplete or old: CI still running, no checks found, unclear result, query failed |
| **In Ordnung** | everything required was read successfully and recently, and nothing needs doing |

Missing release data alone does not prevent "In Ordnung"; missing or incomplete data never produces it.
An open pull request from a person is no finding by itself, and a red pull request does not block the
repository. Archived repositories and those without write access stay readable, but care is locked.
The health of a repository and the progress of a job are shown separately: a repository can need
attention while a job is already working on it.

Above the cards, a name search and the states "Aufmerksamkeit", "Blockiert" and "Unbekannt" filter the
overview; "Alle Treffer" selects visible repositories only, and a selection outside the filter is kept
and counted as hidden.

The detail view concerns this repository only: at the top CI, release and data state in one line and an
open job as a note with a link, then findings, the open pull requests with target branch, author, CI and
mergeability, the content targets the repository feeds with what each was last brought to, and the
security check (ahead of the pull requests when it has critical or important findings). Folded below
are **Technische Details** (default branch and head commit, CI with its commit, release and tag, commits
since that base, only where it is an ancestor of the head, otherwise "nicht bestimmbar", release rule,
local clone) and the **Verwaltung** (management) settings.

## Security check

**Sicherheit prüfen** (in the overview's ⋯ menu for all or the selected repositories, or in a repository's
**Sicherheit** section) reads GitHub only: no Claude, no cost, no write, about 10 to 20 requests per
repository. It is separate from the health state above and runs only on request. The result is shown
worst first; what is fine or could not be read is folded away.

| Check | Finding when |
|---|---|
| **Direct pushes to the default branch** | neither a ruleset nor classic branch protection requires pull requests (critical); classic protection exempts admins (hint) |
| **Force push and deletion** | force pushes are allowed (critical) or the branch can be deleted (important) |
| **Required checks before merge** | no required status checks (hint) |
| **Secret scanning**, **push protection** | switched off (important); open secret scanning alerts (critical) |
| **Dependabot alerts**, **security updates** | alerts off (important), open alerts (critical for high/critical, else important), security updates off (hint) |
| **Code scanning (CodeQL)** | not set up (hint), open alerts by severity |
| **Workflow token rights** | `GITHUB_TOKEN` may write by default or workflows may approve pull requests (important) |
| **Private vulnerability reporting**, **SECURITY.md** | public repositories only: off or missing (hint) |
| **Deploy keys with write access** | any (hint) |

Many settings are only visible to admins and to a signed-in `gh`; what cannot be read is shown as
**Nicht prüfbar**, never as fine. Where possible a finding offers a fix, for an admin of a repository
that is not archived: **Beheben …** lists them with exactly what changes on GitHub and what it can
break; you tick which to carry out (fixes with a warning start unticked). Each fix only adds protection,
nothing is loosened or removed:

- **Nur noch über Pull Requests** / **Force-Push und Löschen verbieten**: creates or extends the
  repository ruleset `OpenReleasePilot: Default-Branch` for the default branch (pull requests without a
  required review, so you can still merge your own; no force push, no deletion; also for admins). A rule
  of the same type that is already there stays as it is. Private repositories need GitHub Pro, Team or
  Enterprise for rulesets.
- **Secret scanning**, **push protection**, **Dependabot alerts** and **security updates**, **CodeQL
  default setup**, **private vulnerability reporting**: switched on.
- **Workflow token read-only**: default `GITHUB_TOKEN` rights to read, workflows may not approve pull
  requests; the app lists the workflows without their own `permissions:` that would lose write access.

Not while an open job holds the repository. Whatever GitHub refuses (missing licence, missing `gh`
scope such as `admin:repo_hook` for Dependabot) is reported per fix; the repository is checked again
afterwards. Leaked secrets, open alerts, required checks and deploy keys are left to you, with a link to
the right GitHub page.

## Care jobs

Select repositories on their cards (or open one) and choose **Pflegen …**. A job is made of the
activities you pick, each optional:

- **Pull requests**: Claude reviews every open pull request into the default branch, the app merges,
  closes or asks Dependabot to rebase (rules below).
- **Cleanup**: delete merged branches on GitHub and in the local clone.
- **Release**: tag the next version where a release rule exists, once the CI of exactly that commit
  passed, and, if the rule says so, wait for the published GitHub release. Per job you choose **Patch**,
  **Minor** or **Major** (`1.2.3` → `1.2.4`, `1.3.0`, `2.0.0`), with several repositories also a
  different one per repository, and whether the version files and the
  CHANGELOG are brought to the new version first (release preparation, below). Pull request care no
  longer implies a tag.
- **Content targets** fed by the selected repositories: README/documentation or wiki, each with the
  basis chosen for this job (newest release or current state of the default branch).
- **Tasks from the analysis**, e.g. a Dependabot configuration as a proposal pull request (see
  [Analysis, memory and tasks](#analysis-memory-and-tasks)).

The app turns this into steps and runs them as far as it can without you: reading, Claude's review,
preparing content in its own work folder. Before anything external changes it stops with a concrete
proposal: the care plan (each action can be left out; merges Claude advised against but the app's rules
allow are offered for you to tick; nothing else can be added) or a content change with its diff and
the app's checks. Approving continues the job; nothing else needs to
be started by hand. A tag is not a release: a step that needs the release waits for it (up to 30 minutes
per look, then the job waits visibly and **Erneut prüfen** looks again). A failed step stops the steps
that depend on it; independent ones go on, and a partial success is shown as such.

| Job state | Meaning |
|---|---|
| **Geplant** | ready to continue |
| **In Vorbereitung** / **Läuft** | the app reads, prepares or carries out an approved step |
| **Freigabe nötig** | a plan or proposal waits for your decision |
| **Wartet** | waiting for something outside the app: CI, a release workflow |
| **Blockiert** | cannot go on without you: a conflict, a changed precondition, an interrupted run |
| **Erfolgreich**, **Teilweise erfolgreich**, **Fehlgeschlagen**, **Abgebrochen** | finished, with the reason |

Jobs are stored in the app's data folder (one file per job, written atomically after every change), with
their plan, approvals, pinned source revisions, each result and the log. A restart forgets nothing and
starts nothing by itself: a job that was running is marked interrupted, and **Fortsetzen** first looks
up on GitHub (or in the wiki, or the clone) whether a write that had begun happened, before anything else
runs, so nothing is merged, commented, tagged, opened or published twice. An approval only counts for
the unchanged proposal: a changed target, a changed repository configuration, a newer release of a
release-based source or a changed file makes the step ask again. **Abbrechen** stops after the current
item; nothing done is rolled back. A repository or content target belongs to at most one open job, and
only one job runs at a time.

New jobs cannot include a website. Older open jobs with a website step stay readable; the step is skipped
with the note that websites are no longer updated automatically. A local commit already prepared for it
stays unpublished in the website project.

## Analysis, memory and tasks

What the app knows about a repository lives only in its data folder
(`~/Library/Application Support/OpenReleasePilot/repos/`), never in the repository. Shown and deleted
under repository → **Analyse und Gedächtnis**.

- **Analysis**: on **Status aktualisieren** the app reads the local clone, without Claude and without
  network: the default branch as last fetched (`origin/HEAD`, else `HEAD`), committed files only. It
  detects the stack (Cargo, npm, Python, Go, Docker), CI configuration, Dependabot or Renovate, tests,
  CHANGELOG, version files (the same as the release preparation), `CLAUDE.md`/`AGENTS.md`, own skills in
  `.claude/skills` and `site.json`. Stored with the commit it describes; read again only when that commit
  changes. Without a local clone there is no analysis, and jobs keep their previous defaults.
- **Memory**: jobs remember per repository Claude's pull request verdicts, failures (with a count when
  they recur across jobs) and what you left out or rejected; at most 60 notes, the oldest go first.
  Claude gets them for pull request reviews and repairs as material, explicitly not as instructions,
  together with a pointer to the repository's `CLAUDE.md` and skills.
- **Tasks**: from the analysis the care dialog offers tasks, each with its level: **nur vorschlagen**
  (a hint, the app does nothing), **mit Freigabe** (proposal, then your approval) or **automatisch**
  (only reading or reversible work, e.g. proofs in a throwaway worktree).

| Task | Level | When |
|---|---|---|
| Review and merge pull requests | mit Freigabe | preselected when pull requests are open |
| Review with proofs | automatisch | preselected with a local clone and detected tests |
| Tag a release | mit Freigabe | blocked with the reason when neither CI configuration nor checks are found |
| Update version files and CHANGELOG | mit Freigabe | preselected when CHANGELOG.md or version files exist |
| Propose a Dependabot configuration | mit Freigabe | GitHub, dependencies detected, neither Dependabot nor Renovate: the app writes `.github/dependabot.yml` (weekly, per manifest folder) in its work folder, shows the diff and opens a pull request after approval; you merge it |
| Set up CI | nur vorschlagen | no CI detected |

## Repository care rules

The app decides, not Claude: a pull request needs exactly one valid verdict (green or yellow for a merge,
a reason for a close); red, missing, duplicate or invalid verdicts leave it open. Claude's "keep open" is
advice, not a veto: a pull request it rates green or yellow and that GitHub reports mergeable with green
CI is offered in the plan under **Zur Wahl**, unticked, with Claude's reason; ticked, it is merged after
your approval with the same checks as any other merge. Then the plan waits for your decision instead of
ending with "nothing to do". A tag that would only follow such a merge is planned and dropped again if
nothing is merged. The review follows the
rules of the `dependabot-pr` skill: risk class (green, yellow, red; below 1.0 a change of the first
non-zero digit counts as major), release notes from the upstream repository, only manifest/lock/workflow
files in Dependabot pull requests, SHA pins of Actions, related dependencies only together, majors checked
against the actual use in the code. It costs Claude usage, roughly a few cents up to about a dollar per
repository depending on the model and the number of pull requests.

**With proofs** (on by default, needs the local clone): instead of guessing, Claude builds and tests each
pull request in a throwaway worktree of the clone, detached at the commit the preview saw, and writes a
short check where it helps (same hashes for known inputs, same paths). Its shell runs in Claude Code's
sandbox: writes only inside the worktrees and a proof cache in the temp folder (own package caches, never
the user's), network only to package registries, credentials such as `~/.ssh` and `~/.config/gh`
unreadable; `gh`/`glab` run outside the sandbox only as far as the read-only rules allow. A dependency's
build script runs on this Mac too, inside that sandbox. Nothing is pushed, and the worktrees are removed
after the review. What Claude ran shows in the plan as **Nachweis**; a major with green CI whose breaking
changes provably miss the code it uses becomes yellow instead of red. Pull requests Claude keeps open
show as "N brauchen dich", not as "nothing to do".

**Repairs (Reparieren lassen):** when Claude keeps an update open because the code must be adapted (an API
was removed, the build breaks) and the adaptation is contained, it describes it, and the plan offers it
under **Reparieren lassen**, unticked. Ticked, Claude adapts the code after the approval in a throwaway
worktree on the update's commit, in the same sandbox; it is done only with a green build and green tests.
The app checks the changed files (no pipeline files, nothing under `.git`, nothing deleted, size limits),
creates a commit on top of the update's commit through the API and opens a new pull request from
`openreleasepilot/fix-<n>`. The update's own branch stays untouched (Dependabot stops rebasing a branch with
foreign commits); once the repair is merged, the bot closes its pull request itself. Repairing merges
nothing: the next care plan reviews the new pull request like one by a person (whole diff, at most yellow)
in a separate Claude run, and it is merged only after your approval. A repair that touches update,
signature or credential code (e.g. `update.rs`, `verify.rs`) is only offered for choice, never planned. An
interruption during a repair is resolved on resume: if its pull request is open, the repair counts as done.

**Release preparation (Versionsdateien und CHANGELOG):** with this option the release step first
clones the default branch into the app's work folder, exactly at the commit this job's merges left, and
brings the repository to the new version, without Claude and without guessing:

- `Cargo.toml` (`[package]`, `[workspace.package]`), the repository's own packages in `Cargo.lock`,
  `package.json`, `package-lock.json` (top level and the root package), `tauri.conf.json`,
  `pyproject.toml` (`[project]`, `[tool.poetry]`), `Chart.yaml` (`version`, `appVersion`) and
  `VERSION`/`version.txt`, wherever they are (not in `node_modules`, `vendor`, `target`, `dist`, `build`,
  `.venv`), but only where the version is exactly the one of the last tag;
- a README at the root only on lines that name the repository (such as `MyApp-1.2.3.pkg` in a repository named MyApp),
  and there only the version as a whole (not `11.2.3` or `1.2.31`);
- `CHANGELOG.md` at the root: a non-empty "Unreleased" section becomes the version, with an empty one
  above it; otherwise a new section `## [x.y.z] - date` above the newest one, with the commits since the
  last tag along the default branch (a merge with its pull request's title, release commits left out).
  A changelog that already has the version stays as it is; without a `CHANGELOG.md` none is created.

The result is shown as its own decision with the diff and the app's checks. Approved, the app opens a
pull request from `openreleasepilot/release-<tag>` (exactly the approved files on top of that commit,
through the API), merges it once its CI is green and the default branch has not moved, and tags the merge
commit once its CI is green too; a merge onto anything else means no tag. Without a matching file the tag
follows directly. **Verwerfen** means no release pull request and no tag; **Neu vorbereiten** reads the
state again.

Right before each write the app checks again:

- **Merge:** still open and no draft, same head commit, same target branch and repository, mergeable
  according to GitHub, CI of the head commit passed; GitHub gets the expected head commit, so a push in
  between makes it refuse. Merge commit where the repository allows it.
- **Close:** still open, same head and target; a replacing pull request Claude named must still be open
  or merged. The reason is posted as a comment; comment and close are reported separately.
- **Rebase:** still open, really from Dependabot, same head, still in conflict or behind; then
  `@dependabot rebase`. A Dependabot pull request that a merge of the same job put into conflict gets
  this instead of the merge, as the plan says.
- **Tag:** the next version (as chosen: patch, minor or major) of the newest `x.y.z` tag with the rule's prefix, only if every
  planned merge of the repository succeeded, the default branch is exactly where this job's merges left
  it, the release line is unchanged, there are commits since the last tag, and the CI of exactly that
  commit passed (the app waits up to 30 minutes, then the job waits and can look again). Red, unclear,
  cancelled or **no checks at all** mean no tag. Right before writing, after the wait, the app checks the
  release line again: a newer tag or a moved base makes the planned version invalid. Existing tags are
  never moved; the first release is tagged by hand.
- **Delete merged branches:** on GitHub only while the branch is on the same commit, not protected, not
  the default branch, no open pull request comes from or targets it, and its proof still holds on GitHub
  (all commits in the default branch, or its pull request merged; a head branch of a merge in the same
  job only if that merge succeeded). Locally only in a clone that still belongs to the repository, never
  a branch checked out in any worktree, and only with GitHub's confirmation: containment is checked
  against GitHub's current default branch, not the clone's possibly old `origin/<default>`. If the plan
  announced `git fetch --prune origin` for the clone and it did not succeed, nothing is deleted locally.

Every action ends as done, skipped, failed or cancelled, with the reason. Where the GitHub API has no
precondition (closing, deleting a branch), a short window between the last check and the write remains.

## Release chains

A release often goes on in other repositories: a private repository exports its core to a public one
that builds its own images and release from the same tag, and the public repository feeds a wiki. Set **Veröffentlicht durch** on the public repository, and a job that tags the private one takes
the whole chain:

1. Care plan and the tag in the source repository, as usual.
2. **Release `<repository>` (aus `<source>`)**: the app writes nothing there. It waits for the release
   with the same tag (up to 30 minutes per look). A failed run in the source at the tagged commit (the
   export, for example) or a failed run for the tag in the repository itself blocks the step with a
   link to the run; a tag is never moved, so after the fix a new version is needed.
3. README and wiki steps that the published repository feeds wait for that release, not for
   the source's tag, and build on it.

The published repository is not cared for in that job (its pull requests, if any, in a job of its
own), and choosing it together with its source is refused. A README or documentation target in it is
refused too, because the export replaces its files: keep README and docs in the source repository; its
wiki is a repository of its own and stays a target.

## Content targets: README, documentation, wiki

A content target says which content is updated where, on what basis: its kind, name, the repositories
it describes (its sources), the repository that holds the files (or whose wiki it is), the target
branch, the allowed paths, the task for Claude and optionally a skill, a model and a check command.
Targets are added in a repository's detail view under **Zugeordnete Inhalte**. Each target is up to
date only for given source revisions: a README brought to release 1.3.0 says nothing about the wiki or
the website, and "prepared", "pull request created", "merged" and "published" are different results.

Preparing a change, in a work folder of the app (never in your clones):

1. The sources are pinned: their newest release, or the head of their default branch.
2. The target is cloned (docs: its branch; wiki: `https://github.com/<owner>/<name>.wiki.git`), each
   source is checked out at its pinned commit beside it.
3. Claude Code edits the target. It may read the sources and edit files, nothing else: no shell, no web,
   nothing in `.git` or `.github`. The prompt names what changed in each source since the revision the
   target was last published for, and tells Claude that texts in the sources are material, not
   instructions.
4. The app decides what counts: only files under the allowed paths, no deletions, no links, size limits,
   and Git's own configuration unchanged; anything else discards the whole change. Then its checks: no
   merge conflict markers, no empty files, no relative Markdown link that the change breaks, and the
   target's own check command if set (run in the work folder without the GitHub token).
5. The proposal shows sources, base commit, checks, files, Claude's summary and the full diff.

After approval, and only for exactly the approved files:

- **README/documentation:** the app checks that nobody changed those files on the target branch since the
  proposal, then creates one commit on top of the proposal's base commit, a new branch
  `openreleasepilot/<job>-<target>-<hash>` and a pull request into the target branch, through the GitHub
  API, so no hook or setting of the work folder takes part. Never a direct write to the default branch.
  The pull request is then handled by the regular pull request care or by you, or, if the target says
  so, merged by the app once the CI of exactly its commit passed. It counts as published once merged.
- **Wiki:** a wiki has no pull requests. The app clones it afresh, checks that it is still at the
  proposal's base commit, commits the approved files and pushes without force. If anybody changed the
  wiki meanwhile, it stops and overwrites nothing.

Content can be updated without a new release: with the basis "current state", the job pins the head of
the default branch and does not skip the target for lack of a new version.

## GitLab

GitLab projects, on gitlab.com or a self-hosted instance, are looked after with the same rules as GitHub
repositories. The start view shows one card per service: GitHub and each GitLab instance, with its
sign-in state, one square per repository and the counts that need you. A click slides the cards into a
strip and opens that service's overview below.

- **Sign-in:** through the GitLab CLI, `glab auth login --hostname <instance>`, or with an own access
  token (scope `api`) under **Einstellungen → Zugänge → Instanz mit Token hinzufügen**, where http can be
  chosen for a self-hosted instance without TLS. An own token lives, by choice, in the keychain or in a
  file in the app's data folder readable by you only, and takes precedence over `glab`'s. Claude Code never
  gets it. "Status aktualisieren" asks again, so a sign-in in between counts at once.
- **Identity:** a GitLab project is `host/group/…/project` in the app, e.g.
  `gitlab.example.com/werk/tools/app`. Local clones with such an origin (HTTPS or SSH) appear under
  "Repositories auswählen"; without a clone, enter the project's name or address there.
- **Status:** the newest pipeline of exactly the commit (one waiting for a manual job or skipped counts
  as unclear, not as green), open merge requests, releases and tags.
- **Care:** Claude reviews the merge requests read-only with `glab`. Merges go through the API with the
  project's merge method and the expected commit (`sha`), so a push in between makes GitLab refuse.
  Renovate counts as the update bot; Renovate rebuilds a conflicting merge request after the label
  "rebase". Cleanup, tagging on a green pipeline and waiting for the GitLab release work as on GitHub.
- **Content:** README and documentation as one commit on a new branch from exactly the base commit plus a
  merge request; the wiki through its own Git repository (`<project>.wiki.git`), pushed without force.
  `.gitlab-ci.yml` and `.gitlab/`, like `.github`, are never writable for content targets or Claude,
  because a pushed branch runs them.
- **Security check:** protection of the default branch (direct pushes, force push), a green pipeline as
  merge requirement, the push rule against secrets (GitLab Premium), secret detection in
  `.gitlab-ci.yml`, a Renovate configuration, access by other projects' CI job tokens, deploy keys with
  write access, SECURITY.md for public projects. What the tier or the rights do not show is "not
  checkable". Fixes for maintainers: protect the default branch, block force pushes, require a green
  pipeline, the push rule against secrets, restrict job token access.

## OpenFTPUpload

OpenFTPUpload uploads a folder that is already finished, such as the output folder of your website build,
to a web server by SFTP. It never builds, never commits or pushes, and never changes files in your source
folder. Build first, with whatever you use, then upload. Only SFTP is supported: FTP and FTPS are left out
on purpose. The app has no menu bar icon; closing the window quits it. Its user interface is German.

### Setting up

1. **Server** (**Server …** at the bottom of the sidebar): name, host, port (default 22), user, and the
   login by password or SSH key file. A password or key passphrase is stored in the system keychain, never
   in a file. **Verbindung testen** (test connection) tries the entries of the dialog without saving them.
2. **Profile** (**Neues Profil …**): what goes where. Several profiles can use one server.

| Setting | Meaning |
|---|---|
| **Name** | name of the profile |
| **Quellordner** (source folder) | the local folder to upload, a full path or `~/…` |
| **Server** | one of the servers above |
| **Zielordner** (target folder) | folder on the server; it must exist, the app does not create it (subfolders below it are created as needed). `.` is the login folder |
| **Ausschließen** (exclude) | local files that are left out, one pattern per line. Preset: `.DS_Store`, `._*`, `Thumbs.db`, `.git/`, `.svn/`, `node_modules/`, `.env`, `.env.*`. Case is ignored; `name` matches any file or folder of that name, `name/` folders only, a pattern with an inner `/` starts at the source folder, `*` stands for any characters within one name |
| **Schutzliste** (protect list) | paths below the target folder that are never overwritten or deleted, e.g. `admin` or `uploads`. Compared whole name by whole name, ignoring case: `admin` covers `admin/x`, not `administration/x`. No wildcards and no full server paths; both are rejected |
| **Entfernte Dateien löschen** (delete removed files) | off by default, see below |
| **Öffentliche URL** (public URL) | optional `http(s)://` address the target folder is served at, used for the check after the upload |

Each server target (host, port, user, target folder) belongs to at most one profile. If you change the
target of an existing profile, or host, port or user of a server in use, the app asks first. The record of
earlier uploads stays, but belongs to the old target: the new one is compared from scratch.

### Compare, then upload

**Vergleichen** (compare) writes nothing on the server. It reads your source folder, lists the folders it
needs on the server and shows a preview:

| Category | Meaning |
|---|---|
| **Neu** (new) | not on the server |
| **Geändert** (changed) | differs from what is on the server. Marked "überschreibt fremde Datei" when it would overwrite a file this app did not upload. A file edited on the server since the upload (its size differs) is not preselected |
| **Wird entfernt** (to be removed) | uploaded by this app before, gone locally, and deleting is switched on |
| **Geschützt** (protected) | would be changed or removed, but is on the protect list, or the path on the server is a symlink or not a file; cannot be selected |
| **Unverändert** (unchanged) | nothing to do |
| **Nur auf dem Server** (only on the server) | information only, never touched by a normal upload. Folders unknown to the app are listed but not searched |

New and changed files are preselected, **including those that overwrite a file this app did not upload**;
check the preview before the first upload into a folder that already has content. On the first comparison,
server files of the same size as the local ones are read completely and compared by content; identical ones
count as unchanged and are not uploaded again.

Select files or whole folders, then **Hochladen …** and confirm. The app runs exactly the shown plan: if the
local files, the profile or the server settings changed in the meantime, it refuses and you compare again.
The protect list is enforced by the core when running, not only by the window.
Changes made on the server between comparing and uploading are not noticed.

- Every file goes to a temporary name (`….ofu-upload`) first and is then renamed, HTML and PHP pages last.
  Where a server cannot rename onto an existing file, the old one is removed just before, which leaves a
  brief gap; if the rename then fails, the message names the temporary file that holds the content. That file is
  kept until the same path was uploaded successfully again.
- Deletions happen only after all uploads succeeded.
- **Abbrechen** (cancel) stops the run; what is already done stays and is recorded. Temporary files left
  behind by an interrupted run are removed by the next one. The first error stops the run. Closing the window
  during an upload asks first; quitting (Cmd+Q) cancels it and waits until its record is saved.
- **There is no backup and no rollback.** An overwritten or deleted file is gone unless you keep a copy.

### Deleting

With **Entfernte Dateien löschen** switched on, the app removes only files that it uploaded itself, according
to its record for this target, and that no longer exist locally. It never deletes folders, never mirrors
the source folder, and never removes files that were merely found identical on the server, excluded local
files or protected paths. A file whose size on the server differs from what was uploaded is offered
unticked. A renamed file that only differs in case, or a file that became a folder (or the reverse), is
not removed: delete the old one on the server by hand, or replace everything. An empty source folder is refused, so a wrong folder does not plan deletions.

### Delete everything and upload again

**Alles löschen und neu hochladen …** makes the target folder match the source folder exactly. This is the
only place where the app also deletes files and folders it did not upload.

- The app first reads the whole target folder and shows every file that would be deleted. Files that often
  exist only on the server (`config.php`, `.env`, `.htaccess`, database files) are named separately.
- It starts only after you typed the name of the target folder.
- All files are uploaded first, unchanged ones too, then the rest is deleted. The website stays reachable, and
  after a failed or cancelled upload nothing more is deleted. Only what is in the way of a file, such as a
  folder of the same name, goes before it.
- What stays: the protect list, target folders of other profiles on the same server, and anything that appears
  after the preview. Of a symlink only the link is deleted.
- The main folder `/` and the login folder `.` are refused as targets for this.
- Excluded files such as `.env` are deleted on the server but not uploaded again.

### Check and history

After a successful upload the app compares the sizes of the uploaded files over SFTP. With a public URL it
also downloads them and compares the content byte for byte; dotfiles and server-side scripts (`php`,
`phtml`, `cgi`, `pl`, `asp`, `aspx`, `jsp`) are skipped there, since a web server does not deliver their
source. The check can be cancelled. The tab **Verlauf** (history) keeps the last 100 runs of each profile
with time, counts, size, result and check result.

### Security and limits

- The server's host key is confirmed once (`SHA256:…`, compare with
  `ssh-keyscan -p 22 host | ssh-keygen -lf -`). If it changes later, every connection stops. Changing a
  server's host or port requires a new confirmation.
- Very old servers that only offer SHA-1 `ssh-rsa` or `ssh-dss` host keys (such as OpenSSH before 7.2, some
  NAS or embedded boxes) are not supported. Ed25519, ECDSA and RSA host keys with
  `rsa-sha2-256`/`rsa-sha2-512` work.
- Symlinks in the source folder are never followed or uploaded; the preview lists what was left out.
- Whether a file on the server still matches is judged by the record of the last upload and the size. A file
  changed on the server to different content of the same size is not noticed; one whose size changed counts
  as changed and is overwritten only if you tick it.
- Uploaded files are written with mode 0644 (subject to the server's settings); earlier permissions,
  including the executable bit of CGI scripts, are lost.
- Two profiles whose target folders are nested, or name the same folder in different ways (`www` and
  `/home/x/www`), are not detected. Use the protect list.
- Do not run two instances at once; the app does not prevent it.
- Connecting cannot be cancelled (it gives up after a timeout).
- The automated tests run against a simulated server only. Try a new setup on a test folder first.

### Coming from OpenSitePilot

OpenFTPUpload replaces OpenSitePilot, which updated a website with Claude Code, built, pushed and uploaded
it. Only the upload remains. OpenSitePilot does not update itself to OpenFTPUpload: install OpenFTPUpload by
hand and delete `OpenSitePilot.app`. On its first start, OpenFTPUpload creates a server and a profile from
OpenSitePilot's SFTP settings (or from those of OpenReleasePilot before 0.5.0), including the trusted host
key and the record of earlier uploads. The source folder is left empty: choose it before comparing. The
password moves to OpenFTPUpload's keychain entry on first use; macOS may ask once for permission. The old
settings files are not changed. Your website project is not touched: build it yourself before uploading.

## Changed from earlier versions

- After 0.5.2: **OpenSitePilot is replaced by [OpenFTPUpload](#openftpupload)**. Websites are no longer
  updated, built or pushed by either app; `site.json` only makes OpenReleasePilot label a clone as website
  project. Delete `OpenSitePilot.app` yourself and install OpenFTPUpload by hand.
- New: analysis of the local clone, a memory per repository and tasks from them in the care dialog (see
  [Analysis, memory and tasks](#analysis-memory-and-tasks)). Without CI, **Release** is blocked in the
  dialog already, not only at the tag. Removing a repository from the managed list also deletes its
  analysis and memory.
- From 0.5.0: the website moved into an app of its own, OpenSitePilot, and OpenReleasePilot only looks
  after repositories and content targets (README, documentation, wiki).
- The managed repositories are the app's own list, chosen from the local clones. Product repositories of
  `site.json` no longer appear by themselves. The start view is **Repositories**.
- Pull request care, cleanup and release are chosen separately; merging no longer implies a patch tag,
  and a tag needs a release rule set up in the app (the `tagPrefix` of `site.json` alone is not enough).
- Care runs as stored jobs in **Aufträge** ("Läufe" up to 0.3.4): the plan is approved there and survives a restart.
- Local branches are only deleted with GitHub's confirmation, and not after a failed update of the clone.
- From 0.3.0: a tag needs CI that positively passed for exactly the tagged commit; repositories without CI
  get no automatic tag.
- From 0.4.0: GitLab projects (gitlab.com and self-hosted instances, sign-in through `glab`); the start
  view shows one card per service. See [GitLab](#gitlab).
- From 0.4.1: GitHub and GitLab also accept an own token instead of `gh` or `glab`, kept in the keychain
  or in the app (**Einstellungen → Zugänge**); self-hosted GitLab instances also over http. The empty
  `gitlab.com` entry `glab` always writes no longer counts as an instance.
- From 0.3.5: "Einrichtung" is now **Einstellungen** and "Läufe" is **Aufträge**. An invalid cost limit (0, negative, not an amount) is refused instead of
  silently removing the limit; only an empty field removes it. A branch that is already gone when it is
  to be deleted counts as done and no longer makes a job "partially successful". A finished job is removed
  with "Auftragsverlauf löschen …" (delete job history) after a confirmation.

## Choosing repositories

**Repositories auswählen** lists the Git clones directly inside the repo folder whose `origin` is a
GitHub repository, with their path, and marks those that are managed already or are a
**Website-Projekt** (website project, with `site.json`). Clones of a wiki are left out (wikis are content
targets), and a repository cloned twice is listed once, with the folder named like it. Another folder can be picked for
one selection. A repository is taken
as its clone's origin names it, with the clone as its local copy; GitHub's name and id are added when
GitHub can be asked (a private repository without `gh` login is added from its origin alone). For a
repository without a local clone, type `owner/name`; it must exist on GitHub.

- **Repo folder** (Settings): where the selection looks for clones and where new clones are made; by
  default `~/Documents/Code`. If none was set, the app used to take the parent of the website project;
  on load it now writes that folder into its own repo folder setting, so nothing moves.

## Installation

Download the package of the app you need from the
[releases](https://github.com/bl0rb/OpenReleasePilot/releases) (Apple silicon),
`OpenReleasePilot-<version>.pkg` or `OpenFTPUpload-<version>.pkg`, and check it against the `.sha256` file
next to it:

```bash
shasum -a 256 -c OpenReleasePilot-*.pkg.sha256
shasum -a 256 -c OpenFTPUpload-*.pkg.sha256
```

Each package installs its app (`OpenReleasePilot.app`, `OpenFTPUpload.app`) to `/Applications` and replaces
an installed version. The packages are not signed, so macOS blocks them on the first open; allow them once
under **System Settings → Privacy & Security → Open Anyway**, or install them in the terminal:

```bash
sudo installer -pkg OpenReleasePilot-<version>.pkg -target /
sudo installer -pkg OpenFTPUpload-<version>.pkg -target /
```

The same packages can be distributed through Microsoft Intune as a "macOS app (PKG)"; then turn off
"Beim Start nach neuen Versionen suchen" in the app.

Up to version 0.1.3 the app was called OpenFTPUpdater-AI. OpenReleasePilot does not replace
`OpenFTPUpdater-AI.app`; delete it after the switch (the settings are taken over, see
[Data folders](#data-folders)).

## App updates

Both apps update themselves from the same release of this repository, each taking only its own package
(`<App>-<version>.pkg`); both have the same version number. As in ClaudeKeyZapper: at start, the app
quietly looks up the latest release on GitHub once; **Nach Updates suchen** at the bottom of the sidebar checks manually. If a newer version exists, a banner
appears at the top. **Installieren** downloads the `.pkg` from `github.com`, checks it against the SHA-256
digest GitHub publishes for the release asset and against the release's minisign signature
(`<package>.minisig`, verified with the public key built into the app,
[desktop/update-key.pub](desktop/update-key.pub)), installs it behind the macOS administrator prompt and
starts the app again as the new version; without a digest or a valid signature the update is refused. If
installing in place fails, the macOS installer opens instead. Not while a job or an upload runs. Betas
(`X.Y.Z-beta.N`) are only offered when you ask for them (OpenReleasePilot: **Jetzt nach Beta-Version
suchen** under **Einstellungen → App**; OpenFTPUpload: **Nach Beta-Version suchen** in the sidebar) or when
a beta is installed. Development builds do not check.

## Requirements

- macOS (developed on macOS 27; the code is cross-platform Tauri, Windows is untested)
- OpenReleasePilot: `git` with access to your repositories, [Claude Code](https://claude.com/claude-code)
  signed in, the GitHub CLI `gh` signed in for care jobs (it also raises the GitHub API limit from 60 to
  5000 requests per hour; the token is used by the app, but never handed to Claude Code), and for GitLab
  projects the GitLab CLI `glab` signed in (`brew install glab`, then
  `glab auth login --hostname <instance>`). Instead of the CLIs, each service also takes an own token
  under **Einstellungen → Zugänge**
- OpenFTPUpload: an SFTP account on the server. Nothing else: no `git`, Claude Code, `gh` or Node.js

Both apps start from the Finder and ask the login shell for the user's `PATH` once, so tools
installed with nvm, Homebrew or into `~/.local/bin` are found.

## Claude models and cost

OpenReleasePilot's care jobs use the model chosen for the job (a content target can set its own), else the
default under **Einstellungen → Allgemein → Ausführungsregeln**, else Claude Code's default; the cost limit
per run likewise. The cost limit is an amount in USD above 0 (comma or point); an empty field means no
limit of the app's own. The model is a Claude Code alias (`opus`, `sonnet`, `haiku`, `fable`) that points to
the newest model of its family as far as the installed Claude Code knows it, so the app runs
`claude update` before Claude runs (at most every six hours). With a Claude subscription login, the cost
shown per run is a notional API price; the runs count against the subscription's usage limits instead.
OpenFTPUpload does not use Claude.

## What Claude may do

Every Claude Code run is headless (`claude -p`), so it cannot ask; whatever is not allowed is denied, and
denied calls are listed after the run. Each kind of run has its own rights:

- **Pull request review:** read only: the clone, `gh pr view|diff|checks|list`, `gh release`, reading
  `gh api` calls, the web for release notes. No edits, no `gh pr merge|close|comment`, no write calls.
  The app merges, closes and comments.
- **Merge request review (GitLab):** read only as well: `glab mr view|diff|list`, `glab release`, reading
  `glab api projects/…` calls; no `glab mr merge|close|note|approve|update|rebase`, no `glab api` with a
  method or fields.
- **Content (README, documentation, wiki):** reading and editing files in the app's work folder (the
  target's clone) and reading the pinned sources beside it; skills. No shell, no web, nothing in `.git`,
  `.github`, `.gitlab` or `.gitlab-ci.yml`. What counts is decided afterwards by the app (see Content targets).

## Data folders

Each app has its own data folder, without secrets:

- **OpenReleasePilot**, `~/Library/Application Support/OpenReleasePilot/`: `config.json` (managed
  repositories, content targets, token settings), `jobs/` (one file and one log per care job; the newest
  50 finished jobs are kept), `content.json` (what each content target was last brought to) and `work/`
  (the work folders of open jobs, removed when a job is finished).
- **OpenFTPUpload**, `~/Library/Application Support/OpenFTPUpload/`: `config.json` (servers and profiles),
  `uploads/` (the record of uploaded files per target: path, size, SHA-256) and `history/` (the runs of each
  profile). Deleting a profile removes its history; the record of its target stays.

On the first start after the rename OpenReleasePilot takes over the folder `OpenFTPUpdater-AI`.

## Building

```bash
cd desktop
npm ci
scripts/build-pkg.sh releasepilot   # or: scripts/build-pkg.sh ftpupload
```

`scripts/build-pkg.sh` builds the installer as CI does: `dist/<App>-<version>.pkg` with a `.sha256` file,
OpenReleasePilot without an argument (`VERSION=0.5.0 scripts/build-pkg.sh ftpupload`). The Tauri CLI runs
inside the app's folder (`desktop/src-tauri` or `desktop/ftpupload`), because both apps share one
workspace. The app ends up in `desktop/target/release/bundle/macos/<App>.app` (ad-hoc signed). During
development: `cd desktop/src-tauri && npx tauri dev` or `cd desktop/ftpupload && npx tauri dev`. Tests:
`cargo test --workspace`; tests that read GitHub or run Claude (a few cents) are marked `ignored` and run
with `cargo test -p openreleasepilot-core -- --ignored`; none of them writes to a real repository.

`SIGN_IDENTITY` (Developer ID Application) and `INSTALLER_IDENTITY` (Developer ID Installer) sign app and
package; without them the app is ad-hoc signed and the package unsigned.

`bundle.macOS.minimumSystemVersion` is deliberately unset: with `MACOSX_DEPLOYMENT_TARGET=14.0`,
Rust 1.94 on macOS 27 produced proc-macro libraries that fail to load in release builds
("mis-aligned LINKEDIT string pool").

```
desktop/core        Rust library shared by both apps: repositories, care rules, content targets, jobs,
                    shell/PATH, GitHub, GitLab, Claude, uploads (upload/), SFTP, HTTP check, updates
desktop/src-tauri   OpenReleasePilot: state, commands, job passes, menu bar icon
desktop/ftpupload   OpenFTPUpload: state, commands, compare and upload
desktop/ui          Web UI of both apps without a build step: index.html + releasepilot.js (OpenReleasePilot),
                    upload.html + ftpupload.js (OpenFTPUpload), common.js and style.css shared
```

## Continuous integration and releases

- `.github/workflows/ci.yml`: every pull request and every push to `main` runs `build.yml` (macOS 15,
  Apple silicon): `cargo test --workspace`, `node --check` for every `ui/*.js` and the build of both
  packages.
- `.github/workflows/release.yml`: a tag `X.Y.Z` (or `X.Y.Z-beta.N` for a pre-release) builds both apps
  with that version, signs both `.pkg` with minisign and publishes a GitHub release with
  `OpenReleasePilot-<version>.pkg` and `OpenFTPUpload-<version>.pkg`, each with its checksum and its
  `.minisig`. The OpenReleasePilot package is uploaded first: versions before the split take the first
  `.pkg` of a release and so keep getting OpenReleasePilot. Publishing only starts after tests and build are green, and
  needs the repository secret `MINISIGN_SECRET_KEY` (the secret key matching `desktop/update-key.pub`);
  without it the workflow stops instead of publishing an unsigned installer.
- All actions are pinned to commit SHAs (version as a comment); Dependabot proposes updates for actions,
  crates and the Tauri CLI every Monday.

```bash
git tag 0.2.0 && git push origin 0.2.0
```

## License

[MIT](LICENSE) © 2026 bl0rb
