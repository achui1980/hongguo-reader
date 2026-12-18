# openhongguo protocol port

- Repository: https://github.com/Sxuan-Coder/openhongguo
- Fixed reference revision: `b6504425279a0a22714649d38e53825459f78063`
- Upstream module: `github.com/beilunyang/openhongguo`
- License: Apache-2.0; the complete upstream license is in `LICENSE`.
- No Flutter application code or prebuilt platform libraries are included.

The Rust port changes language, error handling and module boundaries. It is not
an upstream SDK release. Preserve this attribution when modifying the port.

Current ported source:

| Upstream | Local |
|---|---|
| `internal/protocol/sign/request.go` query encoding | `src/novel_protocol/query.rs` |
| `internal/protocol/register.go` registration envelope | `src/novel_protocol/registration.rs` |
| `internal/protocol/tt_encrypt.go` tt-data wrapper | `src/novel_protocol/registration.rs` |
| `sdk/model/device.go` device profile fields | `src/novel_protocol/types.rs` |
| `internal/protocol/sign/{prim,sm3,proto}.go` | `src/novel_protocol/signing/{primitives,proto}.rs` |
| `internal/protocol/sign/{aes,const}.go` custom AES-V3 and public tables | `src/novel_protocol/signing/aes_v3.rs` |
| `internal/protocol/sign/{f13,f13_v5}.go` supported field-13 branches | `src/novel_protocol/signing/f13.rs` |
| `internal/protocol/sign/{gorgon,helios}.go` | `src/novel_protocol/signing/{gorgon,helios}.rs` |
| `internal/protocol/sign/{medusa,medusa_v5,medusa_device,request}.go` | `src/novel_protocol/signing/medusa.rs` |
| `internal/protocol/sign/{playback_v5_aes,playback_v5_constants}.go` | `src/novel_protocol/signing/medusa_cipher.rs` |
| `sdk/model/device.go`, `internal/protocol/request.go` default device, User-Agent and device query | `src/novel_protocol/client.rs` |
| `sdk/client.go` guest registration and `sdk/catalog.go` anonymous headers | `src/novel_protocol/{client,profile}.rs` |

Private storage and restricted Rust transport are local adaptations. Novel
chapter methods extend the SDK's shared protocol rather than claiming an
upstream public novel-reading API. Content-key wrapping follows this project's
existing `src/identity.rs`; chapter decryption remains outside this port.

Offline development fixtures contain synthetic identifiers only. Generate them
from the audited fixed revision, not from a production profile:

```sh
rtk proxy python3 tools/export_novel_protocol_fixtures.py \
  --source-dir /path/to/audited/openhongguo \
  --output-dir tests/fixtures/novel_protocol
```

`GOTOOLCHAIN=local`, `GOPROXY=off` and `GOSUMDB=off` prevent dependency or toolchain
downloads during fixture export. Go is used only for this development comparison.
