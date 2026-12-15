# Migration inventory

Source baseline: Basic Next ae215b2 (2026-11-13). The member inventory records
all PUBLIC and EXPORT declarations, including constants and source-only modules.
The owner of every standard module is bnstandardlibs. Current native code is
preserved for compatibility during extraction; this is not evidence that native
code is required. Before ABI migration, prefer BN bodies; a native performance
justification needs measurements. OS calls, cryptography providers and foreign
interfaces retain native integration where the language cannot provide it.

BNString uses `bn_core_string` and the isolated ABI 0 `bn_string` provider,
with `binding 2` thunks and a native archive. BNPallet and BNGraphics remain source-only.
Primary `STRING` operations remain language/runtime operations.

| Module | Current implementation | Contract | Native package / dependencies |
| --- | --- | --- | --- |
| BNString | BN bodies and native ABI 0 | bnstring.md and BNString.binding | bn_core_string; bn_string |
| BNPallet | BN constants (148 CSS Color 4 sRGB values) | bnpallet.md | none |
| BNGraphics | BN source module (`EXPORT IMPORT BNPallet AS Color`) | bngraphics.md | none |
| BNLog | native ABI | bnlog.md | bn_core_log; bn_stdlib/log_abi |
| BNWeb | native/provider | bnweb.md | bn_web; bn_lib_web; Log, Crypto, Dispatch, Compress |
| BNCrypto | native/provider | bncrypto.md | bn_stdlib/crypto*; bn_lib_crypto |
| BNDispatch | native/provider | bndispatch.md | bn_core_dispatch; bn_stdlib/dispatch*; bn_lib_dispatch |
| BNMath | native/provider | bnmath.md | bn_core_math; bn_stdlib/math*; bn_math (NativeProvider) |
| BNData | native/provider | bndata.md | bn_stdlib/dataframe*; bn_data (NativeProvider) |
| BNJson | native/provider | bnjson.md | bn_core_json; bn_stdlib/json*; bn_json (NativeProvider) |
| BNCompress | native/provider | bncompress.md | bn_core_compress; bn_stdlib/compress*; bn_compress (NativeProvider) |
| BNSqlite | native/provider | bnsqlite.md | bn_core_sqlite; bn_stdlib/sqlite*; bn_sqlite (NativeProvider) |
| BNFfi | native/provider | bnffi.md | bn_stdlib/ffi*; bn_lib_ffi |

Contracts currently reside in the core's language/0.7 tree. Native package
names above are migration ownership, not an SDK allowlist. All associated
catalog domains, exported error constants, diagnostics, third-party dependencies,
fixtures and integration tests move with their module. The asset inventory
records actual paths and import references from the baseline. Shared tests stay
with the core only after conversion to a real test library.

Installation: every module goes to share/bn/modules/bn. Existing descriptors go
beside the module; native archives go to share/bn/lib. Catalog and diagnostic
ownership follows the module. No source-only module gets an artificial descriptor.
