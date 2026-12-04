# 第三方代码与许可边界

本仓库主体是独立实现：协议细节来自对官方 App（7.4.20 / 7.4.21）的逆向与真机实测，
方法与证据记在 `docs/notes/REVERSE-BASELINE.md`、`docs/notes/FRIDADUMP-7420-CHECK.md`。

但**不是所有文件都独立**。下面这些模块来自或改写自 NekoSportsWorldTool，
按它的许可（CC BY-NC 4.0）单独处理，不适用本仓库的 MIT。

## NekoSportsWorldTool

- 作者：YanamiNeko
- 原仓库：https://github.com/YanamiNeko/NekoSportsWorldTool
  （原作者已于 2026-11-03 执行「停止维护，仓库清空归档」，原地址当前为空仓库）
- 可核对的镜像：https://github.com/GAN1112233131/NekoSportsWorldTool
- 许可：CC BY-NC 4.0（署名—非商业性使用 4.0 国际）
- 许可全文：[`THIRD-PARTY-LICENSES/NekoSportsWorldTool-CC-BY-NC-4.0.txt`](THIRD-PARTY-LICENSES/NekoSportsWorldTool-CC-BY-NC-4.0.txt)

### 一、复制并改写（衍生自其代码，CC BY-NC 4.0）

| 文件 | 与上游的重合情况 |
| --- | --- |
| `src/api/gt4image.rs` | 首提交时与上游同名文件 99% 相同、**242 行连续相同**；当前仍有 61 行连续相同（Sobel、非极大值抑制、模板匹配） |
| `src/api/gt4.rs` | 首提交时 80% 相同、110 行连续相同；当前 13 行连续相同（`get_w` 明文拼接、验证响应解析） |

这两个文件按 CC BY-NC 4.0 分发：**保留署名，禁止商业使用**。

### 二、复用片段（CC BY-NC 4.0）

| 文件 | 与上游的重合情况 |
| --- | --- |
| `src/api/cheat.rs` | 规范化后 74 行相同，含 7 条中文提示文案 |
| `src/api/guard.rs` | 规范化后 46 行相同 |

同样按 CC BY-NC 4.0 分发。

### 三、仅参考思路与公式（MIT）

| 文件 | 说明 |
| --- | --- |
| `src/track/biomech.rs` | 步频/步幅结构体与限速公式与上游 `crates/route-planner` 同构，最长 10 行连续相同，实现为重写 |
| `src/track/kinematics.rs` | 同上，最长 10 行连续相同 |
| `src/api/ai.rs` | 接口字段与解析顺序参考，最长 7 行连续相同 |

这三处属于「看了做法自己写」，按本仓库 MIT 分发。

## 许可边界

- 除上表第一、二节列出的文件外，本仓库其余代码为 MIT。
- 一旦分发包里包含第一、二节的文件，**整个衍生作品**对外分发时受 CC BY-NC 4.0 的非商业条款约束。
- 如需纯 MIT 分发，必须先把 `gt4.rs`、`gt4image.rs`、`cheat.rs`、`guard.rs` 重写到不再包含上游表达。

## Leaflet

- 项目：https://leafletjs.com
- 版本：1.9.4
- 许可：BSD-2-Clause（许可证全文 `src/web/frontend/vendor/leaflet/LICENSE`）

随二进制分发（`/vendor/leaflet/…` 静态路由），不再从 CDN 拉取——外链被拦时
控制台会整页静默失效（#86）。

## 其它

- 协议字段名（`reason`、`count`、`rrid`、`createTime` 等）、RSA 模数、`setLeft` 换算常数来自服务端报文或官方 JS，属于协议事实，不是任何人的表达。
- 文档 `docs/` 与上游 `docs/` 无连续 3 行以上的重合。
- 若原作者认为还有未标注的来源，指出文件与函数即可，这边会补署名或直接重写。
