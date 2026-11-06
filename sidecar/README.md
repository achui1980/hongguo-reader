# Persistent MetaSec signer

Build with Java 8+ and Maven:

```sh
rtk mvn -f sidecar/pom.xml -B package
```

The runnable jar is `sidecar/target/signer-sidecar-0.1.0.jar`. It contains
Unidbg 0.9.9/Unicorn2, not application APKs, MetaSec native libraries or licenses.
The compatibility profile is the M0-verified Hongguo **7.4.3.32 ARM64** profile.

## Explicit external runtime configuration

Set these variables to absolute paths before launching Java (or populate
`SignerConfig.env` in Rust):

| Variable | Required value |
| --- | --- |
| `HG_SIGNER_APK` | Local 7.4.3.32 APK |
| `HG_SIGNER_LIBRARY` | Matching ARM64 `libmetasec_ml.so` |
| `HG_SIGNER_S4_CONSTANT` | M0-extracted `s4-constant.bin` |
| `HG_SIGNER_PREFIX_CONSTANT` | M0-extracted `signing-prefix.bin` |
| `HG_SIGNER_LICENSE` | Local UTF-8 license file |
| `HG_SIGNER_STATE_DIR` | Writable, dedicated emulator filesystem root |
| `HG_DEVICE_ID`, `HG_INSTALL_ID` | Optional existing identity; default empty |

Use a private state directory per process/identity. Do not share it between
concurrent sidecars. SharedPreferences compatibility remains process-local,
matching M0; the emulator root does not imply full SDK state persistence.
APK metadata supplies the package name through Unidbg's existing callback.
No device registration is performed.

```sh
# After exporting the external configuration above, from the repository root:
rtk proxy java -jar sidecar/target/signer-sidecar-0.1.0.jar
# Offline verification: no HTTP calls, prints only returned header names/counts.
rtk proxy python3 tools/smoke_signer.py
# Stronger supported-input acceptance: runs M0, two JSONL requests, then two
# Rust-facing requests with the exact same external URL/headers/config/identity.
rtk proxy python3 tools/compare_signer_m0.py --m0-dir /absolute/path/to/m0
```

## Interface and startup semantics

Each UTF-8 JSON line is exactly one request:

```json
{"id":"opaque-id","url":"https://reading.snssdk.com/reading/test?x=%2f&x=2+3","headers":{"User-Agent":"offline-smoke"}}
```

Success is `{"id":"opaque-id","headers":{...}}`; only headers actually returned
by native code are included. Empty/odd/duplicate/invalid output fails. Header
sets can vary by URL and runtime state: the offline smoke currently produces
`X-Neptune`; the protocol does not require fabricated `X-Gorgon`/`X-Argus`.
The synthetic smoke is only a liveness check. The equivalent-input acceptance
uses the existing M0-supported request as a control and verifies its observed
six-header family for both persistent requests, including Rust's HeaderMap path.
Inputs and baseline signature values remain in private temporary storage and
are deleted on exit; only names/counts/correlation/safe outcomes are printed.
Failure is `{"id":"opaque-id","error":{"kind":"init|sign|protocol","message":"sanitized diagnostic"}}`.
Malformed input without a recoverable ID uses `"id":""` and exits nonzero.
Any failure is terminal; EOF closes the engine. JSON duplicates and trailing
tokens are rejected. Lines including newline are capped at 256 KiB.

There is deliberately no unsolicited ready frame. Java initializes once, on
the first valid request, so initialization failure can carry the caller's ID.
`Signer::start(config: SignerConfig) -> Result<Signer>` confirms process spawn;
`Signer::sign(&mut self, url: &str, headers: &HeaderMap) -> Result<HeaderMap>`
confirms initialization/signing under the request deadline. Both brief API
signatures are preserved. `HeaderMap` is the re-exported `http::HeaderMap`;
names are case-insensitive/lowercased by that type. Values and URL text are
passed without normalization. Duplicate values/non-text HTTP header values
are rejected locally because the specified JSON object cannot represent them.

Rust defaults: 30-second deadline (including first initialization and blocked
stdin), 256-KiB request/response, 16-KiB retained stderr. Limits are configurable
with 16-MiB request/response and 1-MiB stderr ceilings. Failures poison/reap the
child; Drop kills/waits and joins pipe workers. Unix processes get their own
process group so inherited pipe holders are killed as well. Windows process-tree
cleanup has not been validated and needs a Job Object before broader deployment.
Rust captures/drains stderr without exposing it in errors. Java suppresses raw
dependency logging and uses only fixed diagnostics on stderr. Do not print
returned maps or raw protocol frames in callers.

Native config success requires an actual Boolean true and both registered
native contexts. The earlier application-context call legitimately returns
null in M0; it is not misrepresented as boolean success. The exact observed JNI
callback owner is `com/bytedance/mobsec/metasec/ml/MS`, while native dispatch is
through `ms/bd/c/k3`. Only verified callback signatures/opcodes are allowed;
callback exceptions are latched even if Unidbg catches an emulation exception.
Unidbg `acceptMethod`/`acceptField` discovery delegates to AbstractJni as in M0;
discovery is not callback execution. Actual callback invocations remain guarded.
Standard String/package callbacks delegate to the M0-used AbstractJni behavior.
