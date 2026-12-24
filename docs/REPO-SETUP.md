# Repository setup and housekeeping (AC, in the browser)

I cannot change GitHub or GitLab settings. These are the clicks. Status on Dec 15: GitHub default branch is already `main`.

## GitHub: ac-pcr1/qlx

1. **Default branch** (already `main`; check). Settings > General > Default branch > pencil icon > pick `main` > Update.
2. **Delete stale branches.** Code tab > "Branches" (or `/branches`) > trash icon on each branch that is not `main` and whose
   work is merged. Today: `claude/project-thread-oxdppu` (its commits are in main), `claude/project-thread-bezljo`
   (check first: other threads may still be pushing to it). Tick Settings > General > "Automatically delete head branches".
3. **Require CI on main.** Settings > Rules > Rulesets > New ruleset > New branch ruleset.
   - Name `main`. Enforcement status: Active.
   - Target branches > Add target > Include default branch.
   - Tick **Restrict deletions** and **Block force pushes**.
   - Tick **Require status checks to pass**. Add checks (type to search; they appear after they have run once):
     `rust`, `versions`, `windows`, `windows-installer`, `mac-app (mac-arm64)`. Leave "Require branches to be up to date" off
     while many threads push.
   - Do not tick "Require a pull request before merging" if you want to keep pushing straight to main.
   - **Bypass list** (top of the ruleset) > Add bypass > Repository admin (Role) > "Always allow". You, as owner, then push
     straight to main even when checks are red; everyone else has to pass them. Note: this also applies to Claude threads
     only if they push as you; they use your token, so they are exempt too. If you want them held to CI, set the bypass to
     "Exempt" only for you and have threads open PRs.
   - Create.
4. **Tags.** Same page, New tag ruleset, Include `v*`, tick Restrict deletions, Restrict updates. Release tags stay put.
5. **Actions.** Settings > Actions > General: "Allow all actions" is fine; Workflow permissions: "Read and write" (the release
   job uploads files with the built-in token).
6. **Secrets** for signing: see docs/RELEASE.md. Packages: after the first tag, github.com/ac-pcr1?tab=packages > qlx >
   Package settings > Change visibility > Public if the image should be pullable without login.

## GitLab (private host)

The cloud cannot reach GitLab, so you push it from your PC (C:\ac-pcr1\qlx).

1. New project > **Create blank project** (not "Import": the history is fresh and tiny, `git push` is simpler). Name `qlx`, group
   `<group>`, Visibility Private, **untick** "Initialize repository with a README".
2. On your PC:
   ```
   cd C:\ac-pcr1\qlx
   git remote add gitlab https://<gitlab-host>/<group>/qlx.git
   git push gitlab main --tags
   ```
3. Settings > Repository > Branch defaults > Default branch `main` (GitLab uses the first pushed branch, so this is usually
   already set) > Save. Settings > Repository > Protected branches: `main`, Allowed to push: Maintainers (you).
4. **Keep it in sync.** Either `git push gitlab main` after each batch of work, or pull mirroring: Settings > Repository >
   Mirroring repositories > Git repository URL `https://github.com/ac-pcr1/qlx.git` > Mirror direction **Pull** > Save. Pull
   mirroring is a Premium feature on some installs and the GitLab host must reach github.com; if the option is missing, use the push.
5. **Repoint the deploy.** The hosted deploy (<deploy-host>) today rebuilds from GitLab `qlx-dev` main. In its Launch/deploy
   settings change the repository from `<group>/qlx-dev` to `<group>/qlx` and keep branch `main`. The new repo's
   `Dockerfile` builds the Rust binary; nothing else changes. Do this only at cutover (docs/CUTOVER.md); until then the deploy stays on qlx-dev.
   Remove any webhook or mirror that still points at qlx-dev from the old project afterwards.

## Archive qlx-dev, after cutover

Only after the cutover checklist (docs/CUTOVER.md) is ticked and the new deploy has run a week without a rollback:

- [ ] Hosted deploy points at `qlx` (above) and works.
- [ ] Every machine runs the Rust build (`GET /api/about` says `"runtime":"rust"`).
- [ ] Anything still wanted from qlx-dev (stations, importers, Eos tools) is copied or noted in qlx docs.
- [ ] `git tag legacy-node-final` on qlx-dev main, pushed. Open issues and PRs closed or moved.
- [ ] README of qlx-dev: add a top line "Archived: replaced by ac-pcr1/qlx".
- [ ] GitHub qlx-dev: Settings > General > scroll to Danger Zone > **Archive this repository**. (Reversible.)
- [ ] GitLab qlx-dev: Settings > General > Advanced > **Archive project**. (Reversible.)
- [ ] Keep it for at least a year; do not delete.
