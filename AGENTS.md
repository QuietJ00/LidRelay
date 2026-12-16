# LidRelay release requirements

Follow [CONTRIBUTING.md](CONTRIBUTING.md#release-gate) for every change. Before merging or releasing, trace affected and adjacent workflows, derive failure cases beyond the reported symptom, test recovery and re-check old UI paths, duplicated controls, alignment and accessibility. Add a repeatable regression test for each reproducible bug when feasible. Record the evidence and any gaps on the exact PR revision. Review the synthetic UI images and exercise affected flows that the fixtures do not cover.

Resolve blockers, rerun affected tests and renew the independent review after changes. Never attest to your own independent review. Use the protected main branch and `bash release.sh PR_NUMBER` for official packages. Keep signing keys and personal data out of CI.
