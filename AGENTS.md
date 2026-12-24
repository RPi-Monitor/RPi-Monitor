# Agent guidance

## Agent skills

### Design and delivery workflow

- Start substantial feature or architecture work with `/grill-with-docs`.
- After the grill settles the decisions, use `/to-spec`, then `/to-tickets`,
  then `/implement` per ticket. `/to-spec` and `/to-tickets` publish to GitHub
  Issues as described in `docs/agents/issue-tracker.md`.
- Apply the `rust-port` label to every new spec and implementation ticket from
  this workflow. Do not alter unrelated existing issues.
- Use `/tdd` at agreed public behavior seams and `/code-review` before closing
  implementation work.

### Pull requests and website progress

- Never merge a pull request yourself. Leave every merge to the user, even when
  checks pass. Agents may create branches, commit, push and open or update PRs,
  but must leave them open.
- Never push directly to `main` or rewrite shared branches.
- Keep Rust port progress visible on the website. When a feature completes a
  roadmap phase or starts the next one, update `site/index.html` and related
  `site/assets/` as part of the same feature branch.
- Put website progress updates in a dedicated commit on the feature branch,
  separate from code commits. Do not open a separate branch or PR solely for
  website progress unless the user asks.
- Validate website changes with `make -C docs html`, `bash site/build.sh`, and
  `git diff --check`.

### Domain language and decisions

- Read `GLOSSARY.md` and relevant records in `docs/adr/` before design or
  implementation work.
- Use the glossary's canonical terms in plans, specs, tickets and tests.
- Keep `docs/devel/target-architecture.md` as the consolidated target design
  and `docs/devel/roadmap.md` as the development phase plan.
- Record a decision as an ADR only when it is hard to reverse, surprising
  without context, and the result of a real trade-off.

### Issue safety

- Create new issues only for the feature or work the user has asked to take
  through the workflow.
- Never retag, edit or close existing issues unless the user asks.
- Check the current repository and issue labels before any GitHub write.
