# Agent guidance

## Mandatory context

- Before any modification, read `GLOSSARY.md`, the applicable ADRs in
  `docs/adr/`, `CODING_STANDARDS.md` and `docs/testing-strategy.md`.
- Before writing tests, read `docs/testing-strategy.md`.
- Keep `docs/developer_manual/target-architecture.md` as the consolidated
  target design and `docs/devel/roadmap.md` as the development phase plan.

## Missing tools

- Always ask the user how to proceed when a required tool is missing. Present
  the choice between installing it on the system and authorizing a temporary
  installation, and wait for the decision before installing anything.

## Developer documentation

- The developer manual is the mdBook project under `docs/developer_manual/`.
- Ask the user for explicit authorization before modifying any developer
  documentation or its diagrams.
- Keep the developer manual factual about implemented behaviour; do not present
  planned behaviour as existing.
- When a code or architecture change affects the existing developer manual or
  its diagrams, update them in the same commit as the change, after the user
  has authorized the documentation update.
- After updating the rendered documentation site (`docs/user_manual/`,
  `docs/developer_manual/`, `site/`, or their diagrams), use the
  `/documentation-review` skill so the user can validate and comment on the
  built pages. Do not use it for plain Markdown reference files that are not
  published in `_site` (ADRs, `GLOSSARY.md`, `CODING_STANDARDS.md`,
  `docs/devel/roadmap.md`, or steering documents).

## Agent skills

### Design and delivery workflow

- Start substantial feature or architecture work with `/grill-with-docs`.
- After the grill settles the decisions, use `/to-spec`, then `/to-tickets`,
  then `/implement` per ticket. `/to-spec` and `/to-tickets` publish to GitHub
  Issues as described in `docs/agents/issue-tracker.md`.
- Apply the `rust-port` label to every new spec and implementation ticket from
  this workflow. Do not alter unrelated existing issues.
- Handle one issue at a time, in dependency order; do not start a blocked
  issue.
- An audit recommendation is not an order to modify code: verify the finding,
  present the options and ask for a decision when the point is debatable or out
  of scope.
- Use `/tdd` at agreed public behavior seams and `/code-review` before closing
  implementation work.

### Pull requests and website progress

- For every new feature or ticket, create a dedicated branch from an up-to-date
  `origin/main` named `<type>/<ticket-number>-<short-summary>`, where `<type>`
  is `feat`, `fix`, `docs` or `chore` (for example
  `feat/477-data-dumper-renderer`).
- Changes not tied to a ticket still use a dedicated branch from `origin/main`
  with a `docs/` or `chore/` prefix and a descriptive summary.
- Never commit on `main`, never push directly to `main` and never rewrite
  shared branches.
- When the work is ready, push the branch and open a pull request against
  `main`. The user reviews and merges it.
- Never merge a pull request yourself, even when checks pass. Agents may create
  branches, commit, push and open or update PRs, but must leave them open.
- Keep Rust port progress visible on the website. When a feature completes a
  roadmap phase or starts the next one, update `site/index.html` and related
  `site/assets/` as part of the same feature branch.
- Put website progress updates in a dedicated commit on the feature branch,
  separate from code commits. Do not open a separate branch or PR solely for
  website progress unless the user asks.
- Validate website and documentation changes with `make -C docs html`,
  `mdbook build docs/developer_manual`, `bash site/build.sh`, and
  `git diff --check`.

### Commits

- One atomic commit per logical unit, without mixing unrelated changes.
- A commit carries a single logical unit: a refactor mixes neither style
  cleanup nor external link remapping. Review fixes follow in the same commit
  or in a separate `fix:` commit.
- A design change or architecture decision outside the scope of an issue
  requires explicit user agreement; record the decision as an ADR following the
  process below.

### Domain language and decisions

- Use the glossary's canonical terms in plans, specs, tickets and tests.
- Record a decision as an ADR only when it is hard to reverse, surprising
  without context, and the result of a real trade-off.
- Validate an ADR in two distinct steps before writing it:
  1. Present the decision in plain language: problem, options compared, chosen
     option, why, consequences and risks, rejected alternative. The user must be
     able to form an opinion before deciding.
  2. Present the full ADR text for validation before any write to `docs/adr/`.
     Agreement on the principle is not validation of the text.
- Store one decision per file in `docs/adr/NNNN-short-title.md`, with a 4-digit
  number that is never renumbered.

### Language

- Interaction with the user: French.
- Code, code comments, error messages, steering documents (`AGENTS.md`,
  instructions) and reference documentation (`README.md`, `docs/`,
  `GLOSSARY.md`, `CODING_STANDARDS.md`): English.

### Code, tests and validation

- Coding rules are defined in `CODING_STANDARDS.md`; test and validation rules
  in `docs/testing-strategy.md`.
- Follow the layers, interfaces, conventions and test practices already present
  in the repository.
- Documentation and tests in the same commit say the same thing: a guarantee
  written in `docs/` is verified by a test in that commit.

### Issue safety

- Create new issues only for the feature or work the user has asked to take
  through the workflow.
- Never retag, edit or close existing issues unless the user asks.
- Check the current repository and issue labels before any GitHub write.
