# ObjectStorage Plugin

Rust-based Higress Wasm plugin that forces file downloads for selected Object Storage endpoints by rewriting the HTTP response header `content-disposition` to `attachment`.

## Overview

This plugin is intended to reduce accidental in-browser preview of files served from Object Storage.

The rewrite is applied only when all of the following conditions are met:

- `enable_content_disposition` is `true`
- The request host matches `domain` or one of `domains`
- The request path matches `path_prefix` or one of `path_prefixes`
- The response is not a `3xx` redirect

If the upstream response already has `content-disposition: attachment` with extra parameters such as `filename`, the plugin keeps the original value unchanged.

## Behavior

- Missing `content-disposition` becomes `attachment`
- Non-attachment `content-disposition` is replaced with `attachment`
- Existing `attachment` values are preserved
- Redirect responses are skipped
- Host matching ignores case, port, and a trailing `.`
- Path matching ignores the query string

## Configuration

The plugin accepts JSON configuration.

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `enable_content_disposition` | `bool` | `false` | Enables the header rewrite feature |
| `domain` | `string` | `""` | Single host to protect |
| `domains` | `string[]` | `[]` | Additional hosts to protect |
| `path_prefix` | `string` | `""` | Single path prefix to protect |
| `path_prefixes` | `string[]` | `[]` | Additional path prefixes to protect |

Notes:

- At least one host must be configured, otherwise the plugin does nothing.
- If no path prefix is configured, all non-empty request paths under the matched host are eligible.
- Path prefixes may be written with or without a leading `/`.

## Example

Protect one download domain:

```json
{
  "enable_content_disposition": true,
  "domain": "download.example.com"
}
```

Protect multiple domains and selected object paths:

```json
{
  "enable_content_disposition": true,
  "domains": ["download.example.com", "files.example.com"],
  "path_prefixes": ["/bucket-a/", "bucket-b/private/"]
}
```

## Higress WasmPlugin Example

The following example shows how to pass the plugin configuration through a Higress `WasmPlugin` resource:

```yaml
apiVersion: extensions.higress.io/v1alpha1
kind: WasmPlugin
metadata:
  name: objectstorage
  namespace: higress-system
spec:
  defaultConfig:
    enable_content_disposition: true
    domains:
      - download.example.com
      - files.example.com
    path_prefixes:
      - /bucket-a/
      - /bucket-b/private/
  url: oci://ghcr.io/your-org/higress-plugins-objectstorage:latest
```

If you prefer to scope the plugin with Higress routing rules, you can place the same config under `matchRules[].config` instead of `defaultConfig`.

## Local Development

Format:

```bash
cargo fmt --all
```

Lint:

```bash
cargo clippy -p objectstorage --all-targets --all-features -- -D warnings
```

Test:

```bash
cargo test -p objectstorage --lib
```

Build the Wasm target:

```bash
cargo build --target wasm32-wasip1 -p objectstorage --release
```

## Build Wasm Image

Build the container image that exports `plugin.wasm`:

```bash
docker build -f objectstorage/Dockerfile .
```

## Limitations

- This plugin changes browser download behavior. It is not a substitute for authentication or authorization.
- If the same files are reachable through other domains, gateways, redirects, or backend proxies, those paths must be protected separately.
