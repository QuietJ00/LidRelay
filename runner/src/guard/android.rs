use super::*;
use files::{home, Scratch};
use std::{fs, path::PathBuf};

/// The user wants an APK file. In doubt the build is offered, because it needs an approval and a
/// request that was missed would end without a word about the APK. So a request counts unless the
/// APK is clearly only the subject of something else.
pub(crate) fn requested(text: &str) -> bool {
    let text = text.trim();
    let apk = rx!(r"(?i)(?:(?-u:\b)apks?(?-u:\b)|안드로이드\s*설치\s*파일)");
    let negative = rx!(
        r"(?i)(?:빌드|생성|제작)(?:하)?지\s*(?:마|말)|만들지\s*(?:마|말)|\b(?:don['’]t|do\s+not|never)\s+(?:(?:try|want|need)\s+to\s+)?(?:build|make|create|generate|export|assemble)\b(?:[^.!?\n]*\bapks?(?-u:\b)|\s*$)"
    );
    if !apk.is_match(text) || negative.is_match(text) {
        return false;
    }
    // A build request is always about the app: "APK 분석 화면을 고치고 빌드해줘".
    let build = rx!(
        r"(?i)빌드(?:까지|도|를|을|좀)?\s*(?:(?:다시|새로|좀|진행|완료)\s*)*(?:해\s*(?:줘|주[세십시실라])|부탁)|\b(?:and|then)\s+(?:re)?(?:build|make|create|generate|export|assemble)\s+(?:an?|the|me)\b[^.!?\n]*\bapks?(?-u:\b)"
    );
    if build.is_match(text) {
        return true;
    }
    // Leave out the mentions that are only a subject, then look for a request in the rest.
    let subject = rx!(r"(?ix)
        # APK 분석 보고서를 만들어줘 / APK와 AAB 차이를 표로 만들어줘
        (?-u:\b)apk\s*(?:파일)?\s*(?:을|를|의|로|,|와|과|이랑|랑|하고|&)?\s
            (?P<gap>[^.!?\n]{0,30}?)
            (?:(?:분석기|뷰어|(?:리더|분석하는|비교하는)\s*앱|도구|스크립트|글|버튼|페이지|기능|워크플로|서버|화면|코드|방법)(?:을|를)?|(?:문서|보고서|표)(?:를|로)?)
           \s*(?:새로|하나|좀|다시)?\s*(?:만들|작성|추가|구현|정리)
        # APK 빌드 없이 / APK는 만들 필요 없어
        |(?-u:\b)apk(?:는|은|를)?\s*(?:빌드|생성|만들)(?:는|은)?\s*(?:없이|필요\s*(?:는\s*)?없|하지\s*않아도)
        # APK 만들어서 설치했더니 튕겨 / APK 빌드하고 나서 나는 오류 고쳐줘
        |(?-u:\b)apk(?:를)?\s*(?:만들어\s*(?:서\s*설치했|봤)|빌드하고\s*(?:나서|있는데))
        # APK 만들 수 있어? / apk 만들고 싶은데 어떻게 해?
        |\Aapk(?:를)?\s*만들(?:\s*수\s*(?:있어|있나|있나요|있을까)|고\s*싶은데\s*어떻게\s*\S+)\s*\?\s*\z
        # an APK parser / read the APK and write a report
        |\b(?:create|write|make|add|build)\s+(?:an?\s+|the\s+)?apk\s+(?:analy[sz]er|parser|viewer|reader|downloader|scanner|upload\s+page|comparison\s+table|signing\s+guide|documentation)\b
        |\b(?:analy[sz]e|inspect|read)\s+(?:an?|the|this)\s+apk\s+and\b
        # a script that builds an APK / a button to export an APK
        |\b(?:create|write|make|add)\s+an?\s+(?:\w+\s+){0,2}(?:script|button|workflow|page|command)\s+(?:that|which|to)\s+(?:will\s+)?(?:build|export|install|create)s?\s+(?:an?|the)\s+apk(?-u:\b)
        # how do I build an APK / the error I get when I build the APK
        |\bhow\s+(?:do\s+I|can\s+I|to)\s+(?:build|make|create|export)\s+(?:an?|the)\s+apk(?-u:\b)
        |\berror\s+I\s+get\s+when\s+I\s+(?:build|make|create|export)\s+(?:an?|the)\s+apk(?-u:\b)
        |\b(?:command|script)\s+to\s+(?:build|make|create|export)\s+(?:an?|the)\s+apk\s+fails\b
        |\b(?:no\s+need\s+to\s+build|without\s+building)\s+(?:an?|the)\s+apk(?-u:\b)");
    // "APK 만들고 보고서도 만들어줘" and "APK와 설명서를 만들어줘" ask for the file as well.
    let also =
        rx!(r"(?:만들|뽑)|(?:빌드|생성|제작|추출)\s*(?:까지|도|를|을)?\s*(?:하고|해|한|부탁)");
    let later = rx!(
        r"(?i)(?:만들어|뽑아|(?:빌드|생성)\s*해)\s*(?:줘|주)|(?:다시|새로)\s*(?:만들어|뽑아|빌드|생성|줘|주)|\b(?:build|make|create|export|run)\s+(?:it|one|a\s+new\s+one|the\s+app)\b"
    )
    .find_iter(text)
    .last()
    .map(|m| m.start());
    let rest = subject.replace_all(text, |c: &regex::Captures| {
        let own = c.name("gap").is_some_and(|gap| {
            let gap = gap.as_str().replace("만들어 주는", "");
            let list =
                rx!(r"(?i)(?-u:\b)apk\s*(?:파일)?\s*(?:와|과|이랑|랑|하고|,|및|그리고|\+|&|하나(?:랑|와))\s")
                    .is_match(&c[0])
                    && !rx!(r"차이|비교|관련|구조|원리").is_match(&gap);
            list || also.is_match(&gap)
        });
        // "APK 새 기능 추가해서 다시 생성해줘", "APK 만들어서 설치했는데 튕겨. 다시 만들어줘"
        let end = c.get(0).map_or(0, |m| m.end());
        let own = own
            || later.is_some_and(|start| start >= end)
            || rx!(r"\A\s*(?:해서|하고|하여|한\s|된\s|고\s|어서|아서|후\s|뒤\s|다음\s)")
                .is_match(&text[end..]);
        if own {
            c[0].to_owned()
        } else {
            " ".into()
        }
    });
    // The rule of 17.5.0
    let create = rx!(
        r"(?i)빌드|생성|제작|만들|만드|뽑아|내보내|패키징|\b(?:assemble|build|rebuild|generate|produce|export|create|make|package|compile)\b"
    );
    let question = rx!(r"(?i)이유|방법|원인|왜|설명|안됨|오류|실패|\b(?:why|how|explain)\b");
    let imperative = rx!(
        r"(?i)(?:빌드|생성|만들|제작|뽑아|내보내)(?:\s*진행)?(?:해|어)?\s*(?:줘|주세요|하고|고|서\s)|^(?:please\s+)?(?:build|generate|make|create|export|assemble)\b"
    );
    let handed = rx!(
        r"(?i)(?-u:\b)apk\s*(?:파일)?\s*(?:도|만|를|을|로)?\s*(?:좀\s*)?(?:줘|주세요|부탁|추출해)|\b(?:give\s+me|need|want|as|into)\s+(?:an?|the)\s+apk(?-u:\b)"
    );
    apk.is_match(&rest)
        && (handed.is_match(&rest)
            || create.is_match(&rest)
                && (!question.is_match(&rest) || imperative.is_match(rest.trim())))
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
