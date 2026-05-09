# ObjectStorage Plugin

这是一个基于 Rust 的 Higress Wasm 插件，用来通过改写 HTTP 响应头 `content-disposition` 为 `attachment`，强制指定 Object Storage 下载域名上的文件走下载而不是浏览器内联预览。

## Overview

这个插件的目标是降低用户在浏览器中直接预览对象存储文件的概率。

只有同时满足以下条件时，插件才会改写响应头：

- `enable_content_disposition` 为 `true`
- 请求 host 命中 `domain` 或 `domains`
- 请求 path 命中 `path_prefix` 或 `path_prefixes`
- 响应不是 `3xx` 跳转

如果上游响应已经带有 `content-disposition: attachment`，并且还包含 `filename` 等附加参数，插件会保留原值，不会覆盖。

## Behavior

- 响应缺少 `content-disposition` 时，设置为 `attachment`
- `content-disposition` 不是 `attachment` 时，替换为 `attachment`
- 已经是 `attachment` 的值会被保留
- `3xx` 跳转响应会跳过
- host 匹配时忽略大小写、端口和结尾的 `.`
- path 匹配时会忽略查询串

## Configuration

插件使用 JSON 配置。

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `enable_content_disposition` | `bool` | `false` | 是否启用响应头改写功能 |
| `domain` | `string` | `""` | 单个受保护的 host |
| `domains` | `string[]` | `[]` | 额外受保护的 host 列表 |
| `path_prefix` | `string` | `""` | 单个受保护的路径前缀 |
| `path_prefixes` | `string[]` | `[]` | 额外受保护的路径前缀列表 |

说明：

- 至少需要配置一个 host，否则插件不会生效。
- 如果没有配置路径前缀，则命中 host 后，所有非空请求路径都会生效。
- 路径前缀可以写成带 `/` 或不带 `/` 的形式。

## Example

保护单个下载域名：

```json
{
  "enable_content_disposition": true,
  "domain": "download.example.com"
}
```

保护多个域名和指定对象路径：

```json
{
  "enable_content_disposition": true,
  "domains": ["download.example.com", "files.example.com"],
  "path_prefixes": ["/bucket-a/", "bucket-b/private/"]
}
```

## Higress WasmPlugin Example

下面的示例展示了如何通过 Higress 的 `WasmPlugin` 资源传入这个插件的配置：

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

如果你更希望用 Higress 自己的路由匹配规则来限定插件生效范围，也可以把同样的配置放到 `matchRules[].config` 里，而不是放在 `defaultConfig` 下。

## Local Development

格式化：

```bash
cargo fmt --all
```

静态检查：

```bash
cargo clippy -p objectstorage --all-targets --all-features -- -D warnings
```

测试：

```bash
cargo test -p objectstorage --lib
```

构建 Wasm 目标：

```bash
cargo build --target wasm32-wasip1 -p objectstorage --release
```

## Build Wasm Image

构建会导出 `plugin.wasm` 的容器镜像：

```bash
docker build -f objectstorage/Dockerfile .
```

## Limitations

- 这个插件改变的是浏览器的下载行为，不能替代鉴权或授权。
- 如果同一批文件还能通过其他域名、网关、跳转链路或后端代理访问，这些入口也需要分别保护。
