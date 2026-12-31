use super::*;
use files::{home, Scratch};
use std::{fs, path::PathBuf};

pub(crate) fn requested(text: &str) -> bool {
    let text = text.trim();
    let apk = rx!(r"(?i)(?:\bapk(?-u:\b)|안드로이드\s*설치\s*파일)");
    let create = rx!(
        r"(?i)빌드|생성|제작|만들|뽑아|내보내|패키징|\b(?:assemble|build|generate|produce|export|create|make)\b"
    );
    let question = rx!(r"(?i)이유|방법|원인|왜|설명|안됨|오류|실패|\b(?:why|how|explain)\b");
    let imperative = rx!(
        r"(?i)(?:빌드|생성|만들|제작|뽑아|내보내)(?:\s*진행)?(?:해|어)?\s*(?:줘|주세요|하고|고)|^(?:please\s+)?(?:build|generate|make|create|export|assemble)\b"
    );
    let negative = rx!(
        r"(?i)(?:빌드|생성|제작)(?:하)?지\s*(?:마|말)|만들지\s*(?:마|말)|\b(?:don't|do not|never)\s+(?:build|make|create|generate|export|assemble)\b"
    );
    apk.is_match(text)
        && create.is_match(text)
        && !negative.is_match(text)
        && (!question.is_match(text) || imperative.is_match(text))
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
