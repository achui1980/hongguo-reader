# Chapter loading: REA APK investigation

## Status

The original desktop chapter backend has not yet been replaced. However, a
focused SDK-based **ciphertext-only probe now succeeds**, including a repeat GET
using the same registered guest and chapter key. No chapter decryption was called.
This demonstrates a usable retrieval path, without proving which single difference
caused the original backend's upstream empty response.

## Verified SDK ciphertext retrieval

The user's acceptance criterion is fetching chapter `content`; the existing
decryption implementation must remain unchanged. The SDK does not need a built-in
reader or decryptor to satisfy this requirement.

- Source revision: `Sxuan-Coder/openhongguo@b6504425279a0a22714649d38e53825459f78063`.
- Isolated source/profile directory:
  `/private/var/folders/ty/lylqjp495yz68yv3l69vn5n00000gn/T/opencode/hg-sdk-novel-ma1_kfze`.
- Downloaded 74 core source/license/module files (469,722 bytes), excluding
  platform binaries. Added only sandbox `sdk/novel_probe.go`,
  `sdk/novel_key_probe.go`, their tests, and `cmd/novelprobe/main.go`.
- Reused the SDK's original encrypted guest registration, persisted guest
  cookies, device query, portable signature generation, and HTTP transport.
  No author-hosted remote signer, original Android App, or local Java signer
  was used in this probe.
- Requests use the SDK API host `api5-normal-sinfonlinea.fqnovel.com`:
  directory `GET /reading/bookapi/directory/all_items/v/`, chapter
  `GET /reading/reader/full/v`, and one normal chapter-key registration
  `POST /reading/crypt/registerkey` for the isolated guest.
- Book `6796531601942514691`: directory returned 500 entries; the first valid
  returned item ID was used. This does not establish catalog completeness.
- Before key registration, chapter responses were valid JSON with
  `crypt_status=2`, seven-character challenge content, and no key version.
  These were correctly rejected as ciphertext, despite the 16 KB response.
- After key registration: HTTP 200, `code=0`, `content` length 6,060 characters,
  valid Base64 decoding to 4,544 bytes, `crypt_status=0`, `compress_status=1`,
  `text_type=2`. Chapter `key_version` equals the registered key's version.
- A fresh repeat invocation made only directory/chapter GETs and again returned
  6,060 characters of encrypted content. No repeated registration was needed.
- `encrypted-chapter.json`, `novel-key-response.json`, and `novel-guest.json`
  are private (mode 0600) and remain in the isolated directory. Do not commit
  their content or mix this guest's chapter key with another device's identity.

Verification:

```sh
# Run from the isolated source directory; the guest/key already exist.
GOTOOLCHAIN=local GOPROXY=off go run ./cmd/novelprobe ./novel-guest.json ./encrypted-chapter.json
GOTOOLCHAIN=local GOPROXY=off go test ./sdk ./cmd/novelprobe -run TestNovelProbe -count=1 -v
```

Three tests pass: ciphertext acceptance without decryption, rejection of missing
content/registration challenges, and key-registration wrapping that preserves
device binding and the existing protocol's IV/padding. Both helper changes were
observed failing before implementation. The formal desktop identity, key files,
reader UI, and decryption code were not modified. Integrating this proven fetch
path with the existing desktop decryptor remains a separate implementation step.

## openhongguo SDK suitability for novel reading

The SDK pinned by the examined open-apex-drama source is
`Sxuan-Coder/openhongguo@b6504425279a0a22714649d38e53825459f78063`.
It cannot directly replace the desktop's novel chapter backend at this revision:

- `sdk/books.go` exposes `Categories` and `CategoryLanding`, which retrieve
  novel category metadata and book lists, not chapter text.
- `sdk/doc.go` lists these two methods as its novel-related capabilities.
- `ListEpisodes` and `ResolvePlayback` are short-drama operations, not novel
  chapter directory and text-reading methods.
- All 54 non-test Go files under `sdk`, `internal/protocol`, and `internal/drm`
  in the pinned revision were fetched successfully and searched. There were no
  implementations referencing `reading/reader/full`, `directory/all_items`, or
  `reading/crypt/registerkey`. Chapter-related hits were only shared error-code
  names in `internal/protocol/codes.go`.
- The complete shared binding dispatch registry also exposes no novel chapter
  directory, chapter text, or chapter decryption operation.

Context7's upstream SDK documentation was checked as supporting context; the
conclusion above is grounded in the exact pinned fork, not in an assumption that
all upstream or future releases have the same capabilities. At the initial scope
check no novel SDK request had been executed, because this revision has no public
chapter-reading method. The subsequent focused extension above demonstrates that
its underlying protocol components can nevertheless fetch encrypted chapters.

Fresh desktop verification:
`cargo test --locked --test runtime_live default_runtime_decrypts_first_chapter -- --ignored --nocapture`
still fails at `Loading chapter` with the empty-response error. Novel reading has
not been restored; the SDK scope check does not establish the upstream cause.

Sources:
- https://github.com/Sxuan-Coder/openhongguo/blob/b6504425279a0a22714649d38e53825459f78063/sdk/books.go#L14-L86
- https://github.com/Sxuan-Coder/openhongguo/blob/b6504425279a0a22714649d38e53825459f78063/sdk/doc.go#L21-L34
- https://github.com/Sxuan-Coder/openhongguo/blob/b6504425279a0a22714649d38e53825459f78063/bindings/internal/dispatch/dispatch.go

## Target and engine

- APK: runtime-assets/hongguo-7-4-3-32.apk in the existing application data directory.
- APK SHA-256: `9e2dc80856f088e2f1184a13d05b0912931e5ddb54559f8a35f71131e7b3c141`.
- REA reports package `com.phoenix.read`, version `7.4.3.32`, code `74332`.
- Engine: official jadx-headless-mcp 0.8.0, SHA-256
  `4b9a01c23845c123c217840182d2b5f2c26a7ca20dec3d08810b310fc80a2372`.
- All findings below are static decompiler evidence unless explicitly identified
  as repository or earlier runtime observations. Static analysis does not prove
  runtime execution, server policy, or APK authenticity.

## Confirmed findings

### 1. Original chapter construction

`com.dragon.read.reader.utils.ChapterOriginalContentHelper.e` constructs a
reader-SaaS `FullRequest`, assigns itemId and bookId, obtains keyRegisterTs from
`wl7.i.g`, optionally assigns reqType, and calls `ep8.a.a().getFullRxJava`.
The observed trace path is `/reading/reader/full/v`. The method treats unsuccessful
business codes and absent data as errors; it does not repair empty HTTP responses.

Evidence: `ev_ac793762fbc8063b67f627ace08a45cdc8453e7a9314abcbcd38a7b4f974b866`.

`wl7.i.g` reads the persisted `key_timestamp`, defaulting to zero. Therefore zero
is an original supported default, not by itself evidence of the current failure.

Evidence: `ev_a401b9ea529020287bc179a590b499714c63b6a330db9b0ced7d5226ec3b93d3`.

### 2. Registration state includes klink_egdi

`com.bytedance.bdinstall.a1.b` parses `klink_egdi` from the device registration
response and passes valid data to the installation-state cache. Its large
decompiled control flow has duplicated-block and type-inference warnings, so
only the explicit field extraction/cache calls are relied upon here.

Evidence: `ev_29ca7ba83b949841efb4c6692ff6e15a3125b83afc940bb5db041e18279920ac`.

`h90.m.e` obtains klink_egdi from current installation state or shared preferences
and exposes it as field `p0.f59877f`.

Evidence: `ev_c3a5dc19f742fd7c968eb7ce484be880ba314b1f5023855077f98cfe12695c3c`.

`com.bytedance.bdinstall.f.b` inserts that field as the `klink_egdi` common query
parameter when nonempty. The older `NetUtil.putCommonParamsWithLevel` route also
inserts it. The implementation also supplies cdid and additional installation
and device metadata absent from the desktop's reduced common query.

Evidence:
- `ev_91688f6b4e8ce252abacade8bd9a9010d27c8edf89cf9b89ac15d1b50810ae2c`.
- `ev_3a222f86387c19744a373f630d678cf9e6add434665b4995d8c829be1771adce`.

Repository comparison: `src/model.rs::DeviceRegisterResponse` keeps only numeric
and string DID/IID and explicitly discards unknown token fields. `src/api.rs`
does not send klink_egdi. This is a confirmed gap, **not yet a confirmed required
field or root cause**. Its semantic role must not be inferred from its name.

### 3. One original signing route uses the desktop opcode

`NetworkParams.tryAddSecurityFactor` flattens request header pairs and invokes
`ms.bd.c.k3.a` with opcode 50331649 (`0x03000001`) for its HTTP signing branch,
then converts returned header pairs to a map. The decompiled method has duplicated
control-flow warnings; the explicit opcode/call is the relied-upon observation.

Evidence: `ev_9642c7fb4e98f1cac750b17e6a7b82031bc76a241df3943cb8d6ef2f5cb5c531`.

`k3.a` is native. Java decompilation cannot establish native signing equivalence.
The sidecar also invokes `0x03000001`, so opcode mismatch alone is not a supported
explanation. Matching opcode or header names does not prove accepted signatures,
equivalent native state, or that every original request follows this Java path.

Evidence: `ev_9a523f5f79de7482cb60ccf103ad185e924f3ce5e722686d51bd8cc693e49a1a`.
Repository comparison: `sidecar/src/main/java/local/hongguo/SignerMain.java`.

## Earlier runtime evidence and failed hypotheses

- Desktop detail and catalog succeed; chapter returns HTTP 200 with zero body
  bytes, before JSON parsing or decryption.
- Removing the trailing slash or extra chapter query fields did not restore it.
- Adding observed Java-layer request headers did not restore it.
- A proxy and independently re-registered scratch identity did not restore it.
- Original App displayed other chapter text with the emulator's proxy/IPv6
  configuration. Those observations do not establish equivalent desktop transport
  or native signing state, nor prove all displayed content was freshly fetched.
- The retained EmptyResponse classification corrects a misleading JSON error;
  it does not restore chapter content.

## Unresolved questions / next controlled comparisons

### Controlled registration-token experiment

A fresh registration in an isolated copy returned a nonempty `klink_egdi`
(56 characters; the JSON string representation was 58 bytes). A temporary,
process-local probe appended that exact returned token to the chapter URL before
signing, using the same newly registered identity. The existing live first-chapter
test still failed with `EmptyResponse`. Therefore adding this token alone does
not restore reading; combinations with other missing state remain untested.
The real data directory was not modified. All temporary diagnostics and token
storage were removed; no global token cache was retained in production code.
The probe log is retained outside the repository as `hongguo-klink-probe.log`
in the approved OpenCode temporary directory; it contains field names/lengths,
not token values.

### Original emulator identity comparison

With the user's explicit approval, a read-only extraction from the running
emulator's `com.phoenix.read` preferences obtained its persisted `device_id`
and `install_id`. Only those two fields were substituted in a private copy of
the desktop data directory. The normal provisioned desktop signer and request
construction were retained; original tokens, cookies and native signing state
were not transplanted. Both extracted identifiers were positive numeric strings.

The existing `default_runtime_decrypts_first_chapter` test loaded book metadata
and the directory, then failed with `EmptyResponse` at chapter loading (6.04
seconds). A temporary GET-only transport guard prevented registration/key POSTs
during this comparison and was removed afterwards. No real desktop identity or
emulator preferences were changed. Therefore substituting the original App's
persisted ID pair alone did not restore reading; the experiment does not exclude
associated identity state or confirm the pair against a new runtime URL capture.
The private inputs and sanitized test log are retained in
`hg-emulator-id-yrgl4tek` under the approved OpenCode temporary directory, not in
the repository.

### Further MetaSec initialization evidence

- `u2.toNativeValue` serializes 17 ordered entries. The sidecar's initialization
  array matches this field order; field values and runtime equivalence have not
  been established. Evidence:
  `ev_31783b2dfb20657aba819774a81331474487e710e206b6ca3b035b163fe41d8b`.
- Original launch task `com.dragon.read.app.launch.task.e3.b` sets an
  `IMsSettingConfig`, fetched-DID provider, compliance callback, and application
  settings fetch/update providers before calling `MSManagerUtils.init`.
  Its settings provider includes `ms_settings_prefix_8`. The sidecar does not
  implement this original callback/update path. This is a confirmed structural
  difference, not proof of server rejection. Evidence:
  `ev_4efde7e4ecf38f286defa4f50c6e00e894dc2a271e5e10337d461793ad3f3630`.
- `s2.setMsSettingConfig0` stores the supplied callback in `r3`, rather than
  adding a field to the 17-entry initialization array. Evidence:
  `ev_7f38818b27e8388ac1f931e618b86b13a2e1582acf7868d126d53d31485f03bf`.
- `i3.c` invokes native configuration opcode `0x04000001` and schedules `g3`.
  `g3.a` registers the settings fetch/update path through `0x0a000003` when
  providers are configured; with an initially empty DID it can also update the
  fetched DID through `0x0200000e`. Static evidence does not establish which
  branches the observed original chapter request used. Evidence:
  `ev_37deee8776a4f28a1969ea1cc8726222795fd3c479500edbf68b7e41217728c3`,
  `ev_d01591afefe1cabd4673da1512df88984885b64e602734e0cf9ecf20fe6a1103`.
- Device/install setters update the native context through `0x02000002` and
  `0x02000003`. This does not prove the sidecar needs extra setter calls, since
  it already initializes with nonempty DID/IID. Evidence:
  `ev_5e10d805a172e0d4d401690cce125f20e3d07f50147d50ff933143534955ce41`,
  `ev_0ae33bdfdab1acfa1956efb63be36cf337b6982616bd48765de7ca06107dd5ae`.

### Settings registration and first-report experiments

REA traced two distinct settings paths:

- `SwitchManager.b` registers its object through native opcode `0x0a000003`.
  `getAppSettings` delegates to the configured provider, while
  `checkAppSettingsUpdate` delegates to its update callback. Evidence:
  `ev_8664b22c82405e2563c908350171d287fd85823b43ebe944accfb571bb47c5d4`,
  `ev_0dedc0a065d5b63970eda6896fdc4e4f57c12227a543f80a1517f96ef9cdcb94`,
  `ev_3cdb03003bd7d04cbcafeb947343d8f57f1ab4ab09dab949fab14e45f7b0d286`.
- The launch provider returns `{"type":0,"value":1}` for
  `ms_settings_prefix_8` and null for other keys. A sandbox-only sidecar
  registered this object and implemented those return values. Its event log
  confirmed native settings lookups, including the known key. The live chapter
  test still returned `EmptyResponse` (6.02 seconds). An earlier version returning
  an empty string for unknown keys also failed; the exact null-return version
  is the relevant comparison. No update-check invocation was recorded in this
  bounded run. Evidence for the original provider:
  `ev_04e32308c4d651aa5a92aafa7cce497606f06f7b215b8732715558111b09fecd`.
- Separately, `MSManager.report(String,String)` applies the stored
  `IMsSettingConfig` once, before delegating the report. The body has JADX
  fallback warnings, so its decompiled control flow should not be treated as
  a complete runtime trace. The configured callback is
  `com.dragon.read.app.launch.task.x2.settingConfig`, whose smali returns an
  opaque 88-character string. Evidence:
  `ev_57bcdada83a190a2a72d3f366b719657caee2459b373b5df3d1dc582a1d8d87b`,
  `ev_a5593eca11b82cd9cd94693f59bbf68d77815620fc808c88ca34247e407c0e7e`.
- A second, independent sandbox sidecar retrieved the manager context through
  `0x04000002` and supplied that exact APK configuration through the previously
  traced `setMsSettingConfig` native opcode `0x0200000f`. It did not perform a
  report or implement the full launch lifecycle. The live test timed out in the
  signer after 30.03 seconds, before loading book details. This is a failed
  partial reproduction, not evidence that the original configuration is wrong
  or that the server rejected it.
- `k3.b` dispatches through `d3.a`. For callbacks `0x1000000e` and
  `0x1000000f`, the original reads `MSC.GetABSwitch()` and `MSC.GetDelayTime()`;
  the sidecar uses fixed values. Actual original runtime values and their effect
  on accepted chapter signatures remain unmeasured. Evidence:
  `ev_cab0a78f8fce6839843de3c11422df58cddd1f5d968d701ead0c499a51e2479e`,
  `ev_a106d760a5e770958f13c5fbd9838e4a0e8dce0cfaa0c55d8ad4880de7cfde6c`,
  `ev_adc782cd7405dc54e394607451e468c0707329ad954075bb6564b26298db6aa8`.

Both experiments were built with passing Maven package/test runs and kept
outside the repository in `hg-metasec-settings-5j6m20au` under the approved
OpenCode temporary directory. Each used copied device data, without replacing
the real runtime JAR or identity. Their logs and exported REA evidence are kept
there; opaque configuration values are not included in this document. These
experiments do not establish which change, if any, caused previously successful
desktop requests to stop working.

1. Establish the original native settings callback behavior before changing
   the sidecar. Do not transplant another device's identity/token or assume
   that every additional original callback is required for chapter acceptance.
2. Does the sidecar's native state produce equivalent accepted security factors
   for the same URL/headers, rather than merely the same header names?
3. Did server acceptance policy change? No old/new APK pair or retained earlier
   signed request/response baseline has been compared, so the date and nature of
   any change are unknown.

No APK patching, TLS-verification bypass, account login, or real-data identity
reset was performed in this REA phase.
