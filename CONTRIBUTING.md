# Contributing to LidRelay

Create a branch from the latest `main` and open a pull request. Keep private configuration outside the checkout. Before pushing, run the following from the repository root after staging new files.

```sh
python3 -I .github/privacy.py
bash check.sh
gitleaks git --redact=100 --no-banner --log-opts=HEAD .
```

The history scan covers committed changes. Run it again after committing and before pushing. The privacy check flags common personal paths, phone numbers and email addresses in tracked text. Neither scan replaces inspecting the diff, including binary files. The two initial Gitleaks exceptions are pinned to specific findings in the original import.

## Review and merge

GitHub Actions runs on pull requests to main and pushes to main. Separate macOS jobs test the runner, build and check each edition without installing it, run the native fixtures and test the browser checks. **macOS tests and both builds** passes only if all of them pass. `bash check.sh` runs the same parts locally, and `bash check.sh runner` runs one of them. The security job runs the privacy check and Gitleaks. The jobs use hosted runners and read-only repository access. No AI credentials or SSH keys are required in Actions.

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

## Release gate

Every PR to main needs the eight checked evidence lines from the template and the current full head commit in `Review SHA`. Write each result on one line in Korean or English. For an unaffected area, explain why and identify what you checked. Editing the PR refreshes the evidence check without rebuilding both apps. Pushing a new revision invalidates old evidence and requires a fresh independent review.

1. Trace the change from input through persistence, worker, reply and display. In **Risks**, explain how an adjacent workflow could fail even if the reported symptom is fixed. Derive scenarios from the diff. Consider interrupted writes, two overlapping actions, stale state after a restart, user data loss, privilege changes and mixed versions where relevant.
2. In **Regression** and **Recovery**, record triggers, expected and observed results, tests and gaps. Reproduce each defect before the fix when safe, add a regression test where feasible, and test the fix plus an unaffected path. Do not test with real credentials or personal files in CI.
3. In **AI behavior**, state how the change affects judgment, split work, granted features and token use. Separate results from a real AI from results of a stub. Name anything that no real AI has run.
4. Complete the UI audit below for **UI paths** and **Layout**. Check both editions, including old routes to the same action. Use the synthetic `layout-<edition>-<SHA>` artifacts from the app jobs (seven days) or run `CHECK_WEBKIT=1 LIDRELAY_UI_REPORT="$PWD/.build/screens" bash check.sh` on macOS. Fixtures cover general settings, the menu panel, a stopped draft and deletion dialog checks. Inspect changed screens beyond these fixtures and add measurement markers to new critical controls. Exercise keyboard focus and accessibility manually when affected.
5. Record upgrade and client/worker coverage under **Compatibility**. Record data, permissions and secret checks under **Privacy**. The independent reviewer must assess the evidence, seek additional failure paths and reject unsupported claims. Automated checks verify structure and tested geometry. They cannot judge a control's purpose or the quality of a review.
6. Resolve blockers and apply the review and merge process above. Require green **Release review**, **Independent review**, **Secrets and privacy** and **macOS tests and both builds**. Run `bash release.sh PR_NUMBER` on clean, current main before signing either edition. It checks the merged PR, evidence, check results and matching Git trees before and after packaging. Follow [the signing instructions](docs/workspace.md#release-maintainers). Do not publish or install a release with missing evidence, unresolved regressions or untested critical paths.

### 릴리스 필수 검토

모든 PR에서 변경 지점과 연결된 이전 동작을 추적합니다. 신고된 증상 밖에서도 어떤 조건에서 문제가 생길지 추론하고, 재현 조건·예상 결과·실제 결과와 복구 후 데이터 보존 여부를 기록합니다. 재현 가능한 문제는 가능한 한 회귀 테스트로 남깁니다.

두 판의 기존 진입점과 중복 기능, 불필요한 문구, 간격·정렬·잘림, 키보드와 접근성을 검토합니다. 한국어·영어와 밝은 화면·어두운 화면에서 확인하고, 자동 검사에 없는 화면은 직접 확인합니다. PR 양식 여덟 항목에 근거와 미확인 범위를 적고 현재 커밋 전체 해시를 기입합니다. 해당 없는 항목도 판단 근거를 남깁니다.

독립 검토자는 누락된 위험과 검증 근거까지 확인합니다. 수정 후에는 영향받은 검사와 독립 검토를 다시 진행합니다. 필수 검사 네 개와 논의 해결을 확인한 다음 병합합니다. 정식 배포 시 최신 main에서 `bash release.sh PR번호`로 두 판을 함께 준비합니다. 중요 경로를 확인하지 못했거나 회귀 문제가 남아 있다면 배포하지 않습니다.

## UI review before release

Review the entire affected workflow on the final diff, including screens whose code did not change. Record the following in the PR.

- Trace the previous and current entry points through the menu bar, settings, workspace and dialogs. Remove obsolete controls, duplicate actions, stale state, shortcuts and translations. Document intentional alternatives.
- Read each screen without its explanatory copy. Keep visible text that changes a decision, explains a failure or identifies a consequence such as sharing data, permission scope or irreversible changes. Move optional detail into accessible help. Show restart and success messages only when relevant.
- Check spacing, alignment, clipping, scrollbars, keyboard focus and accessibility labels in Korean and English, light and dark, at the narrowest supported width.
- Exercise loading, success, empty, offline, retry and upgrade from the previous release. Verify both clients decode runner responses, including missing optional fields and separate approval data. Test the actual UI with representative runner data.
- Attach sanitized evidence and identify anything untested. Resolve regressions and repeat affected checks after the last fix before release.
