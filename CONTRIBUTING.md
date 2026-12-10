# Contributing to LidRelay

Create a branch from the latest `main` and open a pull request. Keep private configuration outside the checkout. Before pushing, run the following from the repository root after staging new files.

```sh
python3 -I .github/privacy.py
bash check.sh
gitleaks git --redact=100 --no-banner --log-opts=HEAD .
```

The history scan covers committed changes. Run it again after committing and before pushing. The privacy check flags common personal paths, phone numbers and email addresses in tracked text. Neither scan replaces inspecting the diff, including binary files. The two initial Gitleaks exceptions are pinned to specific findings in the original import.

## Review and merge

GitHub Actions runs on pull requests to main and pushes to main or branches under `ci/`. The macOS job runs regression tests and builds and checks the signatures of both editions without installing them. The security job runs the privacy check and Gitleaks. The jobs use hosted runners and read-only repository access. No AI credentials or SSH keys are required in Actions.

A maintainer requests a separate review of the **current PR diff** from someone other than the author or an independent model. Inspect the findings, resolve blockers and repeat the review after changes. For AI review, use a trusted environment outside Actions, disable tools, treat the diff as untrusted input and share only public changes. Never run contributor code on a personal runner. Review changes to `.github/`, `.gitleaksignore`, `.gitleaks.toml` and `check.sh` carefully.

Record the review as a PR comment with the reviewed SHA and outcome. The maintainer then records the independent review as a commit status on that exact SHA. This is a maintainer attestation, not a GitHub account approval. With a single maintainer, a separate GitHub approval is not required.

```sh
# Set reviewed_sha to the exact full commit ID from the review.
[[ $reviewed_sha =~ ^[0-9a-f]{40}$ ]] || exit 1
gh api "repos/QuietJ00/LidRelay/statuses/$reviewed_sha" \
  -f context='Independent review' -f state=success \
  -f description='Independent review completed without unresolved blockers'
```

Use `state=failure` when blockers remain. Only merge the reviewed head after all required checks pass and conversations are resolved. For fork contributions, the maintainer handles the status on the upstream repository. Update installed applications only after merging a tested application change.

## 한국어

최신 main에서 브랜치를 만들고 위 명령으로 로컬 검사를 진행한 뒤 PR을 엽니다. GitHub Actions에서 개인정보·비밀정보 검사와 macOS 회귀 테스트, 로컬판과 원격판의 빌드 및 서명 검증을 실행합니다.

관리자는 작성자와 다른 검토자 또는 별도 AI에 현재 변경분의 검토를 요청합니다. 검토한 커밋과 결과를 PR에 남기고 해당 커밋에만 독립 검토 상태를 기록합니다. 코드가 바뀌면 다시 검토합니다. 필수 검사가 모두 통과하고 논의가 해결된 뒤 병합합니다.
