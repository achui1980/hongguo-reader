use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use hongguo_reader_demo::signer::{HeaderMap, Signer, SignerConfig, SignerError};

const FAKE: &str = r#"
import sys, json, time, os
mode = sys.argv[1]
seen = set()
if mode == 'blocked_write':
    time.sleep(20)
for line in sys.stdin:
    r = json.loads(line)
    if r['id'] in seen: sys.exit(4)
    seen.add(r['id'])
    if mode == 'eof': sys.exit(3)
    if mode == 'timeout': time.sleep(20)
    if mode == 'stderr':
        sys.stderr.write('sensitive-marker' * 100000)
        sys.stderr.flush()
    if mode == 'oversized':
        print('x' * 10000, flush=True)
        continue
    if mode == 'partial':
        sys.stdout.write('{')
        sys.stdout.flush()
        sys.exit(0)
    if mode == 'malformed':
        print('sensitive-marker', flush=True)
        continue
    if mode == 'duplicate':
        print('{"id":' + json.dumps(r['id']) + ',"headers":{"X-Test":"a","x-test":"b"}}', flush=True)
        continue
    if mode == 'bad_header':
        print(json.dumps({'id':r['id'],'headers':{'X-Test':'sensitive-marker\r\n'}}), flush=True)
        continue
    if mode == 'error':
        out = {'id':r['id'], 'error':{'kind':'sign','message':'sensitive-marker'}}
    elif mode == 'init':
        out = {'id':r['id'], 'error':{'kind':'init','message':'sensitive-marker'}}
    elif mode == 'empty':
        out = {'id':r['id'], 'headers':{}}
    elif mode == 'both':
        out = {'id':r['id'], 'headers':{}, 'error':{'kind':'sign','message':'sensitive-marker'}}
    else:
        # Echo exact input only when the expected URL and headers arrived intact.
        good = r['url'] == 'https://example.invalid/a?x=%2f&x=2+3' and r['headers'] == {'x-input':'sensitive-marker'}
        out = {'id': 'wrong' if mode == 'mismatch' else r['id'],
               'headers': {'X-Gorgon':'native-result','X-Argus':'second-result'} if good else {}}
    print(json.dumps(out), flush=True)
"#;

fn config(mode: &str) -> SignerConfig {
    SignerConfig {
        program: "python3".into(),
        args: vec!["-u".into(), "-c".into(), FAKE.into(), mode.into()],
        env: BTreeMap::new(),
        request_timeout: Duration::from_secs(2),
        max_request_bytes: 4096,
        max_response_bytes: 4096,
        max_stderr_bytes: 1024,
    }
}

fn input() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("x-input", "sensitive-marker".parse().unwrap());
    headers
}

fn sign(signer: &mut Signer) -> hongguo_reader_demo::signer::Result<HeaderMap> {
    signer.sign("https://example.invalid/a?x=%2f&x=2+3", &input())
}

#[test]
fn exact_inputs_and_native_headers_across_multiple_requests() {
    let mut signer = Signer::start(config("success")).unwrap();
    for _ in 0..3 {
        let output = sign(&mut signer).unwrap();
        assert!(output.len() == 2, "native header count changed");
        assert!(
            output["x-gorgon"] == "native-result",
            "native output changed"
        );
        assert!(
            output["x-argus"] == "second-result",
            "native output changed"
        );
    }
}

#[test]
fn rejects_protocol_failures_without_exposing_child_content() {
    for mode in [
        "mismatch",
        "malformed",
        "eof",
        "error",
        "init",
        "oversized",
        "partial",
        "both",
        "duplicate",
        "empty",
        "bad_header",
    ] {
        let mut signer = Signer::start(config(mode)).unwrap();
        let error = match sign(&mut signer) {
            Err(error) => error,
            Ok(_) => panic!("must reject invalid response"),
        };
        assert!(!format!("{error:?} {error}").contains("sensitive-marker"));
        let expected = match mode {
            "mismatch" => SignerError::IdMismatch,
            "eof" | "partial" => SignerError::Eof,
            "error" => SignerError::Sign,
            "init" => SignerError::Init,
            "oversized" => SignerError::ResponseTooLarge,
            _ => SignerError::Protocol,
        };
        assert_eq!(error, expected);
        assert!(sign(&mut signer).is_err(), "failed stream must stay closed");
    }
}

#[test]
fn drains_noisy_stderr_without_deadlock_or_leaks() {
    let mut signer = Signer::start(config("stderr")).unwrap();
    assert!(sign(&mut signer).is_ok());
}

#[test]
fn deadline_includes_blocked_response_and_blocked_stdin() {
    for mode in ["timeout", "blocked_write"] {
        let mut cfg = config(mode);
        cfg.request_timeout = Duration::from_millis(150);
        cfg.max_request_bytes = 2_000_000;
        let mut signer = Signer::start(cfg).unwrap();
        let now = Instant::now();
        let url = if mode == "blocked_write" {
            "x".repeat(1_000_000)
        } else {
            "x".into()
        };
        assert!(signer.sign(&url, &input()).is_err());
        assert!(
            now.elapsed() < Duration::from_secs(3),
            "deadline did not terminate child"
        );
    }
}

#[test]
fn rejects_unrepresentable_headers_and_oversized_requests_locally() {
    let mut signer = Signer::start(config("success")).unwrap();
    let mut headers = input();
    headers.append("x-input", "other-value".parse().unwrap());
    assert!(signer.sign("x", &headers).is_err());
    assert!(signer.sign(&"x".repeat(5000), &input()).is_err());
    assert!(
        sign(&mut signer).is_ok(),
        "local rejection must not poison stream"
    );
}

#[test]
fn invalid_configuration_and_spawn_failures_are_sanitized() {
    let mut cfg = config("success");
    cfg.program = "sensitive-marker/missing-program".into();
    let error = Signer::start(cfg).err().expect("missing process must fail");
    assert!(!format!("{error:?} {error}").contains("sensitive-marker"));
    let mut cfg = config("success");
    cfg.request_timeout = Duration::ZERO;
    assert!(Signer::start(cfg).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn finder_launch_finds_java_without_shell_initialization() {
    use std::os::unix::fs::PermissionsExt;

    let home = tempfile::tempdir().unwrap();
    for (relative, label) in [
        (".sdkman/candidates/java/current/bin/java", "sdkman"),
        (
            "custom-sdkman/candidates/java/current/bin/java",
            "custom-sdkman",
        ),
        ("jdk/bin/java", "java-home"),
        ("bin/java", "path"),
    ] {
        let java = home.path().join(relative);
        std::fs::create_dir_all(java.parent().unwrap()).unwrap();
        std::fs::write(
            &java,
            format!(
                "#!/bin/sh\nIFS= read -r request\nprintf '%s\\n' '{{\"id\":\"1\",\"headers\":{{\"x-runtime\":\"{label}\"}}}}'\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&java, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    for expected in ["sdkman", "custom-sdkman", "java-home", "path", "explicit"] {
        let mut cfg = config("success");
        cfg.program = if expected == "explicit" {
            home.path().join("bin/java").into_os_string()
        } else {
            "java".into()
        };
        cfg.args.clear();
        cfg.env.insert("HOME".into(), home.path().into());
        cfg.env.insert(
            "JAVA_HOME".into(),
            if matches!(expected, "java-home" | "path" | "explicit") {
                home.path().join("jdk").into_os_string()
            } else {
                "".into()
            },
        );
        cfg.env.insert(
            "SDKMAN_DIR".into(),
            if expected == "custom-sdkman" {
                home.path().join("custom-sdkman").into_os_string()
            } else {
                "".into()
            },
        );
        cfg.env.insert(
            "PATH".into(),
            if expected == "path" {
                std::env::join_paths([home.path().join("bin"), "/usr/bin".into()]).unwrap()
            } else {
                "/usr/bin:/bin:/usr/sbin:/sbin".into()
            },
        );
        let mut signer = Signer::start(cfg).unwrap();
        let headers = sign(&mut signer).unwrap();
        assert_eq!(
            headers["x-runtime"],
            if expected == "explicit" {
                "path"
            } else {
                expected
            }
        );
    }
}

#[cfg(unix)]
#[test]
fn drop_reaps_the_child() {
    let mut cfg = config("success");
    cfg.args = vec!["-u".into(), "-c".into(),
        "import sys,json,os; r=json.loads(sys.stdin.readline()); print(json.dumps({'id':r['id'],'headers':{'x-pid':str(os.getpid())}}),flush=True); sys.stdin.read()".into()];
    let mut signer = Signer::start(cfg).unwrap();
    let output = sign(&mut signer).unwrap();
    let pid: i32 = output["x-pid"].to_str().unwrap().parse().unwrap();
    drop(signer);
    assert!(unsafe { libc::kill(pid, 0) } == -1, "child survived Drop");
}

#[cfg(unix)]
#[test]
fn timeout_kills_descendants_holding_inherited_pipes() {
    let mut cfg = config("success");
    cfg.request_timeout = Duration::from_millis(150);
    cfg.args = vec!["-u".into(), "-c".into(),
        "import subprocess,sys,time; subprocess.Popen([sys.executable,'-c','import time; time.sleep(20)']); time.sleep(20)".into()];
    let now = Instant::now();
    let mut signer = Signer::start(cfg).unwrap();
    assert!(matches!(sign(&mut signer), Err(SignerError::Timeout)));
    assert!(
        now.elapsed() < Duration::from_secs(3),
        "descendant pipes blocked cleanup"
    );
}

/// Offline signing only; all native resources and writable state are isolated.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires external runtime.json; optional QIDU_SIGNER_PROBE_JAVA/JAR or staged QIDU_SIGNER_PROBE_BUNDLED"]
fn real_java_native_signer_runs_with_finder_environment() {
    let runtime =
        std::env::var_os("QIDU_SIGNER_PROBE_RUNTIME").expect("external runtime config required");
    let paths: BTreeMap<String, std::path::PathBuf> =
        serde_json::from_slice(&std::fs::read(runtime).expect("runtime config unreadable"))
            .expect("runtime config invalid");
    let isolated = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir_in(isolated.path()).unwrap();
    let mut cfg = SignerConfig {
        program: std::env::var_os("QIDU_SIGNER_PROBE_JAVA").unwrap_or_else(|| "java".into()),
        request_timeout: Duration::from_secs(60),
        ..SignerConfig::default()
    };
    for key in [
        "HG_SIGNER_JAR",
        "HG_SIGNER_APK",
        "HG_SIGNER_LIBRARY",
        "HG_SIGNER_S4_CONSTANT",
        "HG_SIGNER_PREFIX_CONSTANT",
        "HG_SIGNER_LICENSE",
    ] {
        if key == "HG_SIGNER_JAR" && std::env::var_os("QIDU_SIGNER_PROBE_BUNDLED").is_some() {
            continue;
        }
        let jar_override = (key == "HG_SIGNER_JAR")
            .then(|| std::env::var_os("QIDU_SIGNER_PROBE_JAR").map(std::path::PathBuf::from))
            .flatten();
        let source = jar_override
            .as_ref()
            .or_else(|| paths.get(key))
            .expect("signer asset not configured");
        let directory = isolated.path().join(key);
        std::fs::create_dir(&directory).unwrap();
        let copied = directory.join(source.file_name().expect("signer asset filename required"));
        std::fs::copy(source, &copied).expect("signer asset copy failed");
        if key == "HG_SIGNER_JAR" {
            cfg.args = vec!["-jar".into(), copied.into_os_string()];
        } else {
            cfg.env.insert(key.into(), copied.into_os_string());
        }
    }
    cfg.env.insert(
        "PATH".into(),
        std::env::var_os("QIDU_SIGNER_PROBE_PATH")
            .unwrap_or_else(|| "/usr/bin:/bin:/usr/sbin:/sbin".into()),
    );
    cfg.env.insert("JAVA_HOME".into(), "".into());
    cfg.env.insert("SDKMAN_DIR".into(), "".into());
    cfg.env
        .insert("HG_DEVICE_ID".into(), "123456789012345".into());
    cfg.env
        .insert("HG_INSTALL_ID".into(), "123456789012346".into());
    cfg.env.insert(
        "HG_SIGNER_STATE_DIR".into(),
        state.path().canonicalize().unwrap().into_os_string(),
    );
    let mut signer = Signer::start(cfg).expect("native signer startup failed");
    let mut headers = HeaderMap::new();
    headers.insert("user-agent", "offline-smoke".parse().unwrap());
    for _ in 0..2 {
        let signed = signer
            .sign(
                "https://reading.snssdk.com/reading/test?probe=finder",
                &headers,
            )
            .expect("offline native signing failed");
        assert!(signed.keys().any(|name| name.as_str().starts_with("x-")));
        assert!(signed.values().all(|value| !value.is_empty()));
    }
}

/// Explicit opt-in; requires packaged Java jar and HG_SIGNER_* external assets.
#[test]
#[ignore = "requires local APK/native/license runtime configuration"]
fn real_java_native_signer_matches_equivalent_m0_input() {
    // Fixture is created outside VCS by tools/compare_signer_m0.py from a fresh
    // offline M0 run. Never include fixture contents in assertion diagnostics.
    let path = std::env::var_os("HG_SIGNER_EQUIVALENT_INPUT")
        .expect("external equivalent-input fixture required");
    let bytes = std::fs::read(path).expect("external fixture unreadable");
    let fixture: serde_json::Value =
        serde_json::from_slice(&bytes).unwrap_or_else(|_| panic!("external fixture invalid"));
    let url = fixture["url"].as_str().expect("fixture URL required");
    let mut headers = HeaderMap::new();
    for (name, value) in fixture["headers"]
        .as_object()
        .expect("fixture headers required")
    {
        let name = http::HeaderName::from_bytes(name.as_bytes())
            .unwrap_or_else(|_| panic!("fixture header name invalid"));
        let value = http::HeaderValue::from_str(value.as_str().expect("text header required"))
            .unwrap_or_else(|_| panic!("fixture header value invalid"));
        headers.insert(name, value);
    }
    let expected: std::collections::BTreeSet<String> = fixture["header_names"]
        .as_array()
        .expect("M0 header family required")
        .iter()
        .map(|name| {
            name.as_str()
                .expect("text header name required")
                .to_ascii_lowercase()
        })
        .collect();
    assert!(!expected.is_empty(), "M0 returned no headers");
    let mut signer = Signer::start(SignerConfig::default()).unwrap();
    for _ in 0..2 {
        let result = signer.sign(url, &headers).unwrap();
        let actual: std::collections::BTreeSet<String> =
            result.keys().map(|name| name.as_str().to_owned()).collect();
        assert!(
            actual == expected,
            "native header families differ from equivalent M0 input"
        );
        assert!(
            result.values().all(|value| !value.is_empty()),
            "empty native header"
        );
    }
}
