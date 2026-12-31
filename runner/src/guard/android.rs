use super::*;
use files::{home, Scratch};
use std::{fs, path::PathBuf};

/// The user wants an APK file itself. In doubt the build is offered, because it needs an approval
/// and a request that was missed would end without a word about the APK.
pub(crate) fn requested(text: &str) -> bool {
    let negative = rx!(
        r"(?i)(?:빌드|생성|제작)(?:하)?지\s*(?:마|말)|만들지\s*(?:마|말)|\b(?:don['’]t|do\s+not|never)\s+(?:(?:try|want|need)\s+to\s+|you\s+)?(?:build|make|create|generate|export|assemble)\b"
    );
    if negative.is_match(text) {
        return false;
    }
    // Drop every mention that is about something else than getting the file.
    let topic = rx!(
        r"(?i)((?:(?-u:\b)apk|안드로이드\s*설치\s*파일)([^.!?\n]{0,24}?))(?:차이|비교|분석|관련|관한|대한|대해|용량|크기|권한|목록|구조|원리|서명|업로드|다운로드|뷰어|설치하는|설치되는|방법|스크립트|버튼|알림|이유|원인|왜|실패|오류|에러|필요\s*(?:는\s*)?없|없이|않아도|(?:하|만들|뽑)고\s*(?:나서|있|싶은데)|만들어\s*(?:봤|서\s*설치)|(?:만들|생성|빌드)(?:어\s*주|하)?는)"
    );
    let step = rx!(
        r"(?i)(?:빌드|생성|제작|만들|뽑)[^.!?\n]*?(?:하고|해서|하여|한\s*(?:뒤|후|다음)|어서|고\s|해\s*(?:줘|주)|어\s*(?:줘|주))"
    );
    let rest = topic.replace_all(text, |c: &regex::Captures| {
        if step.is_match(&c[2]) {
            c[0].to_owned()
        } else {
            " ".into()
        }
    });
    let place = rx!(r"(?i)(?-u:\b)apk\s*(?:파일)?\s*(?:에서|에|의|안)\s");
    let rest = place.replace_all(&rest, " ");
    let english = rx!(
        r"(?i)\b(?:how|why|whether|without|no\s+need\s+to|(?:when|can|could|should|do|if)\s+I|(?:install|open|read|analy[sz]e|parse|inspect|sign|test|compare)(?:s|ing)?|(?:script|command|workflow|button|page|tool|job|function|feature)\s+(?:that|which|to|for))\b[^.!?\n]*?\bapks?(?-u:\b)|\bapks?\s+(?:analy\w*|pars\w*|install\w*|size|build\s+\w+|build\w+|scripts?|viewers?|reports?|tools?|readers?|guides?|manifest|tests?|scanners?|download\w*|upload\w*|pages?|icons?|documentation|docs|comparison|signing|permissions?|structure)\b"
    );
    let rest = english.replace_all(&rest, " ");
    // "apk도 같이 만들어줘", "apk 빌드까지 진행해줘", "앱을 빌드해서 APK로 전달해줘"
    let made = rx!(
        r"(?i)(?:(?-u:\b)apk|안드로이드\s*설치\s*파일)[^.!?\n]{0,60}?(?:(?:빌드|생성|제작|패키징|추출)\s*(?:까지|도|를|을|좀|만)?\s*(?:진행|완료|실행)?\s*(?:까지|도|를|을|좀)?\s*(?:해\s*(?:줘|주|서|라|봐|[.!,]|$)|하고|하여|하자|한\s*(?:뒤|후|다음)|부탁|[.!,]|$)|(?:만들|뽑|내보내)(?:어|아)?\s*(?:줘|주세|주십|주시|주실|주라|줄\s*(?:래|수)|서|라|봐|고\s|자)|뽑아\s*(?:줘|주)|내보내기(?:를|도)?\s*해)"
    );
    let handed = rx!(
        r"(?i)(?:빌드|만들|생성|제작|패키징)[^.!?\n]{0,24}(?-u:\b)apk\s*(?:파일)?\s*(?:을|를|로|으로|도|까지)?\s*(?:제공|전달|저장|첨부|보내|줘|주세요)"
    );
    let needed = rx!(
        r"(?i)(?-u:\b)apk\s*(?:파일)?\s*(?:가|이|도|를|을)?\s*(?:필요|원해|있어야)[^\n]{0,24}(?:빌드|생성|제작|만들|뽑)"
    );
    let ask = rx!(
        r"(?i)\b(?:assemble|build|generate|produce|export|create|make|package|compile|give\s+me|need|want)\b[^.!?\n]*\bapks?(?-u:\b)"
    );
    let given = rx!(
        r"(?i)(?-u:\b)apk\s*(?:파일)?\s*(?:도|만|를|을|로|으로)?\s*(?:좀\s*)?(?:줘|주세요|보내\s*(?:줘|주)|전달해)"
    );
    [made, handed, needed, given, ask]
        .iter()
        .any(|pattern| pattern.is_match(&rest))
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
