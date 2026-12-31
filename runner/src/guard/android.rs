use super::*;
use files::{home, Scratch};
use std::{fs, path::PathBuf};

/// The user wants an APK file itself. In doubt the build is offered, because it needs an approval
/// and a request that was missed would end without a word about the APK.
pub(crate) fn requested(text: &str) -> bool {
    let text = text.trim();
    let negative = rx!(
        r"(?i)(?:빌드|생성|제작)(?:하)?지\s*(?:마|말)|만들지\s*(?:마|말)|\b(?:don['’]t|do\s+not|never)\s+(?:(?:try|want|need)\s+to\s+|you\s+)?(?:build|make|create|generate|export|assemble)\b(?:[^.!?\n]*\bapks?(?-u:\b)|\s*$)"
    );
    let apk = rx!(r"(?i)(?:(?-u:\b)apks?(?-u:\b)|안드로이드\s*설치\s*파일)");
    if negative.is_match(text) {
        return false;
    }
    let Some(first) = apk.find(text) else {
        return false;
    };
    // A build is always about the app: "APK 빌드가 실패했어. 다시 빌드해줘".
    let build = rx!(
        r"(?i)(?:빌드|패키징)\s*(?:까지|도|를|을|좀|만|(?:와|과|랑|하고)\s*\S+?(?:까지|도|를|을)?)?\s*(?:(?:다시|새로|좀|한번|한\s*번|바로|진행|완료|실행)\s*(?:까지|도|를|을|좀)?\s*)*(?:해\s*(?:줘|주[세십시실라]|줄|서|라|봐|[.!,]|$)|하고\s*(?:[^나있싶\s]|나[^서])|하여|하자|한\s*(?:뒤|후|다음)|부탁|끝내|마쳐|마무리|돌려|[.!,]|$)"
    );
    build.is_match(text) || made(text, first.end()) || english(text)
}
/// "만들어줘" makes the APK unless the sentence names another thing to make.
fn made(text: &str, first: usize) -> bool {
    let verb = rx!(
        r"(?i)(?:생성|제작|추출)\s*(?:까지|도|를|을|좀)?\s*(?:진행)?\s*(?:해\s*(?:줘|주[세십시실라]|줄|서|라|봐|[.!,]|$)|하고|하여|하자|한\s*(?:뒤|후|다음)|부탁)|(?:만들|뽑|내보내)(?:어|아)?\s*(?:줘|주[세십시실라]|줄\s*(?:래|수)|서|라|봐|고\s|자|[.!]|$)|내보내기(?:를|도)?\s*해|(?:줘|주세요|부탁|제공|전달|보내|첨부)"
    );
    let own = rx!(
        r"(?i)\A(?:\s|[~,]|(?:파일|결과물?|하나|한\s*개|[0-9]+\s*개|두\s*개|개|버전|최신|새|디버그|테스트용?|설치용?|설치\s*파일|패키지|형태|형식|다시|새로|같이|함께|바로|직접|먼저|빨리|좀|한번|한\s*번|꼭|또|도|만|까지|을|를|로|으로|이|가|은|는)+)*\z"
    );
    let step = rx!(r"[서고며]\s+|[.!?\n]\s*|(?:뒤|후|다음)에?\s+");
    let joined = rx!(r"(?i)\A\s*(?:파일)?\s*(?:와|과|랑|이랑|하고|및|,)\s*([^.!?\n]*)\z");
    let topic = rx!(
        r"차이|비교|분석|관련|관한|대한|대해|용량|크기|권한|목록|구조|원리|서명|방법|이유|원인|설명하|설명해\s*주는|정리한"
    );
    let other = rx!(
        r"(?i)(?:[을를]|는|할|에서|의)\s|뷰어|스크립트|코드|앱|도구|프로그램|버튼|페이지|화면|문서|자료|표(?:로|를)?(?:\s|\z)|보고서|방법|기능|아이콘|이미지|이유|설명|알림|목록|[하만들뽑]고\s*(?:나서|있|싶)"
    );
    let apk = rx!(r"(?i)(?:(?-u:\b)apk(?-u:\b)|안드로이드\s*설치\s*파일)");
    let mentions: Vec<_> = apk.find_iter(text).map(|m| m.end()).collect();
    verb.find_iter(text)
        .filter(|m| m.start() >= first)
        // Text of a normal request. The limit keeps a pasted log fast.
        .take(200)
        .any(|m| {
            let at = mentions[mentions.partition_point(|end| *end <= m.start()) - 1];
            let gap = &text[at..m.start()];
            let tried = rx!(r"\A\s*(?:는|싶은데|있는데|나서|설치했)");
            if gap.len() > 600 || tried.is_match(&text[m.end()..]) {
                return false;
            }
            if own.is_match(gap) {
                return true;
            }
            if let Some(with) = joined.captures(gap) {
                return !topic.is_match(&with[1]);
            }
            match step.find_iter(gap).last() {
                Some(cut) => {
                    own.is_match(&gap[cut.end()..])
                        && rx!(r"(?i)만들|뽑|생성|제작|내보내").is_match(m.as_str())
                }
                None => {
                    // A bare "줘" may belong to any verb: "APK 이름 바꿔줘".
                    !rx!(r"\A(?:줘|주세요)").is_match(m.as_str())
                        && !other.is_match(gap)
                        && !topic.is_match(gap)
                }
            }
        })
}
fn english(text: &str) -> bool {
    let verb = rx!(
        r"(?i)\b(?:re)?(?:assemble|build|generate|produce|export|create|make|package|compile)\b|\b(?:give|send)\s+me\b|\b(?:need|want|deliver)\b"
    );
    // The verb belongs to a question, a condition or a feature of a program.
    let aside = rx!(
        r"(?i)(?:\b(?:how|why|whether)\b[^.!?,\n]*|\b(?:when|can|could|should|do|must)\s+(?:I|we|you\s+think)\s+|\b(?:no\s+need|not\s+have|not\s+need|without\s+having)\s+to\s+|\b(?:script|command|workflow|button|page|tool|job|function|feature|class|app)\s+(?:(?:that|which)\s+(?:will\s+|can\s+)?|to\s+))\z"
    );
    let again = rx!(r"(?i)\b(?:and|then)\s+\z");
    let between = rx!(
        r"(?i)\b(?:that|which|to|about|of|from|for|analy\w*|pars\w*|install(?:s|ed|ing)?|open\w*|read\w*|test\w*|inspect\w*|compar\w*|understand|support)\b"
    );
    let topic = rx!(
        r"(?i)\A\s+(?:files?\s+)?(?:analy\w*|pars\w*|install(?:er|ation)\w*|size|build\s+(?:script|guide|tool|pipeline|workflow|error|process|command)\w*|builders?|scripts?|viewers?|reports?|tools?|readers?|guides?|manifest|tests?|scanners?|download\w*|upload\w*|pages?|icons?|documentation|docs|comparison|signing|permissions?|structure)\b"
    );
    let apk = rx!(r"(?i)\bapks?(?-u:\b)");
    let noun = rx!(
        r"(?i)\bapk\s+build\s*(?:please|again|[.!]|$)|\bapk\b[^?]{0,80}\b(?:re)?(?:build|generate|make|create)\s+(?:it|one|that|again)\b"
    );
    noun.is_match(text)
        || apk.find_iter(text).take(200).any(|m| {
            let start = text[..m.start()]
                .rfind(['.', '!', '?', '\n'])
                .map_or(0, |i| i + 1);
            let mut from = start.max(m.start().saturating_sub(600));
            while !text.is_char_boundary(from) {
                from += 1;
            }
            let clause = &text[from..m.start()];
            verb.find_iter(clause).any(|v| {
                let before = &clause[..v.start()];
                (again.is_match(before) || !aside.is_match(before))
                    && !between.is_match(&clause[v.end()..])
            }) && !topic.is_match(&text[m.end()..])
        })
}
fn ready(sdk: &Path, api: u64) -> bool {
    let tools = if api == 36 { "36.0.0" } else { "34.0.0" };
    sdk.join(format!("platforms/android-{api}/android.jar"))
        .is_file()
        && ["aapt2", "apksigner", "d8"]
            .iter()
            .all(|n| sdk.join("build-tools").join(tools).join(n).is_file())
}
fn plan(base: &Path, s: &Value, files: &Value) -> Result<(Value, PathBuf), String> {
    if rx!(r"(?i)\brelease\b|릴리[스즈]|배포용").is_match(crate::output::request(s)) {
        return Err("배포용 APK는 별도 서명 설정이 필요합니다.".into());
    }
    let script = files["app/build.gradle.kts"]
        .as_str()
        .or_else(|| files["app/build.gradle"].as_str())
        .ok_or("Android app 모듈이 없습니다.")?;
    let required = rx!(r"(?m)^\s*compileSdk(?:Version)?\s*=?\s*(35|36)\s*$")
        .captures(script)
        .map(|c| if &c[1] == "35" { 35 } else { 36 })
        .ok_or("Android SDK 35 또는 36이 명시된 프로젝트가 필요합니다.")?;
    let managed = base.join("android-sdk").join(required.to_string());
    let mut sdk = managed.clone();
    let mut mode = "install";
    let mut api = required;
    let local = home()?.join("Library/Android/sdk");
    let configured = base.join("android-sdk-local");
    for root in [&managed, &local, &configured] {
        if ready(root, required) {
            sdk = root.canonicalize().map_err(error)?;
            mode = "build";
            break;
        }
    }
    if mode == "install"
        && required == 35
        && ready(&configured, 36)
        && files["app/build.gradle.kts"].is_string()
    {
        sdk = configured.canonicalize().map_err(error)?;
        api = 36;
        mode = "compat";
    }
    let tools = if api == 36 { "36.0.0" } else { "34.0.0" };
    Ok((
        json!({"tool":"android","mode":mode,"run":s["info"]["run_id"],"source":sha(files.to_string()),"sdk":api,"required":required,"buildTools":tools,"location":sha(sdk.as_os_str().as_encoded_bytes())}),
        sdk,
    ))
}
pub(super) fn ask(s: &mut Value, action: &Value) -> Result<(), String> {
    s["pending"] = pending(action, "Android SDK · APK", 16)?;
    s["info"]["status"] = json!("awaiting_action");
    s["info"]["phase"] = json!("APK 빌드 승인 대기");
    s["info"]["agent_summary"] = json!("Android SDK · APK");
    s["info"]["final_action"] = json!("needs_user");
    s["info"]["approved"] = json!(false);
    s["approved"] = json!(false);
    Ok(())
}

pub(crate) fn build(base: &Path, s: &mut Value, files: &Value) -> Result<Option<Vec<u8>>, String> {
    let job = state_job(base, s)?;
    let (action, sdk) = plan(base, s, files)?;
    if s["authorized"].is_null() {
        ask(s, &action)?;
        crate::save(base, s)?;
        return Ok(None);
    }
    if s["authorized"] != action
        || !hex(s["install_grant"]["nonce"].as_str(), 32)
        || s["install_grant"]["digest"] != s["authorized_digest"]
        || !verify_authorized(&job, s, &action)?
    {
        return Err("빌드 대상이 변경됐습니다. 다시 승인하세요.".into());
    }
    // Consume the grant before any install/build. A restarted worker must ask again.
    install::clear_grant(s);
    s["info"]["phase"] = json!("APK 빌드");
    s["info"]["agent_summary"] = json!("Android SDK · APK 빌드");
    crate::save(base, s)?;
    let _lock = lock(&base.join("toolchain.lock"), "다른 설치가 진행 중입니다.")?;
    let tmp = Scratch::dir(base, "android-build")?;
    let path = tmp.path();
    fs::write(path.join("input.json"), files.to_string()).map_err(error)?;
    let mut cmd = process::trusted_command(Path::new("/usr/bin/python3"), path)?;
    cmd.args(["-I", "-c", include_str!("android.py")])
        .arg(sdk)
        .arg(action["sdk"].to_string())
        .arg(action["mode"].as_str().unwrap());
    let out = process::capture(cmd, Control::new(&job, s), 1200, true).map_err(error)?;
    crate::check(base, s)?;
    if out.exit != 0 {
        return Err(match out.exit {
            23 => "Gradle 8과 JDK 17을 설치한 뒤 다시 시도하세요.",
            24 => "SDK 호환 설정을 적용할 수 없습니다.",
            25 => "APK 파일을 확인할 수 없습니다.",
            _ => "SDK 준비, 오프라인 빌드 또는 APK 서명 검증 실패",
        }
        .into());
    }
    let p = path.join("verified.apk");
    let meta = fs::symlink_metadata(&p).map_err(error)?;
    if !meta.is_file() || meta.len() > 32 << 20 {
        return Err("APK 파일 오류".into());
    }
    let bytes = fs::read(p).map_err(error)?;
    if !bytes.starts_with(b"PK\x03\x04") {
        return Err("APK 형식 오류".into());
    }
    s["info"]["android_sha"] = json!(sha(&bytes));
    s["info"]["android_sdk"] = action["sdk"].clone();
    Ok(Some(bytes))
}
