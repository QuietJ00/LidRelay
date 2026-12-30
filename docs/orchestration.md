# LidRelay · Orchestration

## One owner, one review

New code and document turns use this flow. It replaces plan, implement, review and final sign-off as four separate calls.

1. **Owner.** One AI plans, writes and answers. It gets the relevant source up front: files changed in this turn, files named in the request, then small sources. Tables are described by size and first lines, not sent. It can search the whole project in one request. Later calls in the same turn also get the files saved since the first call.
2. **Run.** In a code task the owner can request a command. The first command of a job waits for approval and shows the command and its time limit. The approval also covers later commands of that job. Turbo has already given it. Commands run in a private copy without network access, for at most 15 minutes. Small text results are kept. Other files are named as left in the workspace.
3. **Decline.** The job continues without the command and delivers the finished changes. The same tool is not offered again in that job.
4. **Verify.** The runner runs the project's tests. A failure goes back to the owner before a review is bought.
5. **Review.** A different AI reviews only when a file changed or a command ran. It receives the changed source, source connected to it, the text it replaced, the existing tests that changed, recorded results and the answer. A result that was measured before a later code change is marked. Without a change or a run the review is shown as skipped, never as completed.
6. **Settle.** The runner decides from recorded facts, without another model call. Remaining defects and failed tests are added to the answer.

A review in the wrong format is returned once to the same reviewer with the reason. After that another reviewer takes over with the source that was already read, but without the rejected opinion.

Jobs with goals, pilot jobs and jobs started by an older version keep the four stages. Additional advisers in code and document tasks require an explicit /team.

`tests/runner_lean.py` runs these cases against the built runner with fake AI programs.

## Adaptive collaboration (agent turns and explicit /team)

A short prompt can refer to a large deck. A long prompt can ask for one edit.
The dispatch decision belongs to a model with access to the request and bounded evidence.

1. Resolve the project policy and effective profile. Keep saved manual and off choices. Auto is opt-in. Unsaved policies require explicit /team. Eco and isolated mission budgets retain their own paths.
2. At the first eligible planning or agent turn, snapshot executable providers, quota, recent quality and latency, available model IDs, reference metadata and verified excerpts. Skip dispatch if fewer than two providers qualify.
3. Ask one planner for a lead and zero or more distinct, evidence-based questions. A simple task needs no specialists. An explicit /team requests collaboration. A provider pin takes precedence for the lead where possible. Only Codex receives direct image input. It can inspect verified agent attachments for another lead within the specialist budget. Missing visual evidence returns to the original image handling path. Exhausted providers are excluded from further calls for that run until reset.
4. Validate against the local candidates. Run read-only analyses in parallel. Balance permits one specialist call and Deep permits two plus one recovery call. Bound both time and evidence. Never accept commands or modifications from specialists.
5. Feed findings to the main executor as untrusted evidence. Require reconciliation of conflicts and checks against sources. Retain the existing permission path, author tracking, separate blind review and verification. Do not count an advisory call as an independent approval.
6. Save dispatch state before calls. Resume without repeating billed work. On planner or helper failure keep the main path usable. A fresh user turn gets a fresh decision.

### Acceptance

Test short requests with attachments, long simple requests, explicit team, disabled and saved policies, provider exhaustion and pins, malformed responses, restart, role isolation, and the two app builds. Show actual participants once in the existing activity view. Keep the composer free of new controls.
