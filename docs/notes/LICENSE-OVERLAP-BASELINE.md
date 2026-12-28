# 与上游代码的重合基线

这份记录回答一个问题：有人问「你抄了 NekoSportsWorldTool 吗」，除了说「没有」，还能给出什么。

答案是：一份可以自己跑出来的测量，和一份把每处残留都定过性的清单。构成侵权的是**表达**
的复制，不是函数的职责相同；但"职责相同"和"表达相同"之间的界线，靠嘴说没有说服力，
靠数字有。

## 怎么跑

```sh
git clone https://github.com/GAN1112233131/NekoSportsWorldTool /tmp/neko
python3 tools/license_overlap.py --upstream /tmp/neko
```

- 上游原仓库 2026-11-03 已清空归档，`GAN1112233131` 的镜像是停更前最后状态（`555c059`）。
  原地址若恢复，把克隆地址换掉即可，脚本只吃本地路径。
- 退出码 0 表示所有重合都在 `tools/license_overlap_baseline.json` 登记范围内；
  1 表示出现了未登记的配对或超过登记长度，需要人工判一次；2 是参数或路径问题。

## 口径

- **归一化**：逐行 strip 首尾空白，丢掉长度 <3 的行（`}`、`);`、`};`）。这些结构行两侧
  必然相同，保留会把上游每个文件都连成本地每个文件——实测会刷出四百多条假重合。
- **阈值**：连续 ≥5 行完全相同才算一处。
- **排除纯样板**：块内若没有一行 ≥15 字符，视为语法样板（典型是 `#[cfg(test)]` /
  `mod tests {` / `use super::*;` / `#[test]` 这五行），不计入。
- **报告的是最长连续块**，不是"总共有多少行相同"。后者对"是否构成复制"没有意义，
  一百行零散的单行相同不如五行连续更能说明问题，也更不容易说明问题。

这套口径与 2026-12-05 那次全仓审计（#87，@AptS-1547 提的）不同：那次按总行数统计且保留
结构行，所以 `gt4image` 记的是"61 行连续相同"，本轮测到 20 行。**两个数字都不是错的，
只是量尺不同**，不要混着引用。真要对外说明，引本文件的数字，因为它是可复现的那一套。

## 当前结果（2026-12-29）

共 10 对，逐条定性在 [THIRD-PARTY.md](../../THIRD-PARTY.md) 第四节。

| 行数 | 本地 | 上游 | 性质 |
| --- | --- | --- | --- |
| 20 | `src/api/gt4image.rs` | `src/api/gt4image.rs` | CC BY-NC（Sobel / NMS / 模板匹配） |
| 12 | `src/api/policy.rs` | `src/api/policy.rs` | 围栏字段名，事实 |
| 9 | `src/api/cheat.rs` | `src/api/cheat.rs` | CC BY-NC（自查结构体与三态） |
| 9 | `src/api/flow/mod.rs` | `src/track/mod.rs` | 库表列名，事实 |
| 8 | `src/api/gt4.rs` | `src/api/gt4.rs` | CC BY-NC（`get_w` 拼接、响应解析） |
| 7 | `src/api/ai.rs` | `src/api/ai.rs` | 报文键名，事实 |
| 6 | `src/api/guard.rs` | `src/api/submission_guard.rs` | CC BY-NC（台账事件分支） |
| 5 | `crates/pace-forge-protocol/src/crypto/sign.rs` | `src/crypto/sign.rs` | 拼 query 的惯用写法 |
| 5 | `src/track/biomech.rs` | `crates/route-planner/src/biomech.rs` | 疲劳曲线参数 |
| 5 | `src/track/kinematics.rs` | `crates/route-planner/src/kinematics.rs` | 制动距离公式 |

四个 CC 文件是**授权使用**（署名 + 按 CC BY-NC 分发），不是"残留"。要把它们清零只有一条路：
重写到不再包含上游表达——`THIRD-PARTY.md` 的「许可边界」写了这件事，也写了这么做的代价
（GT4 全本地求解那部分要重新啃一遍算法）。

其余六处 43 行是 MIT 侧的残留，全是字段名、公式参数和语言惯用法。

## 什么时候更新这份文件

- 改了那四个 CC 文件的结构，或动了 MIT 侧那六处：重跑脚本，数字变了就同步本文件与
  `tools/license_overlap_baseline.json`。
- 上游镜像消失了：脚本跑不了，本文件就是最后的实测记录，保留它，并在上面注明"上游已不可
  获取，此表为 2026-12-29 实测"。
- 新增了对上游的引用（无论多小）：先跑脚本，把新配对补进基线并在此表登记，再提交。
  **不要**为了让它变绿而调大 `max_lines`——那等于把门拆了。

## 为什么没挂进 CI

镜像仓库随时会消失，挂进 CI 就意味着"上游下线 → 构建变红"，而这事跟代码质量无关。
所以它是发版前和上游变动时的人工检查，跟 `tools/collect_device.sh` 这类一次性工具同一档。
如果哪天这个比对变成必须每次跑，说明重合在增长，那才是更该处理的问题。
