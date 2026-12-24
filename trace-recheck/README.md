# trace-recheck

业务中立的按请求远程证明采集与参考值对比库。

它回答一个问题：**集群实际采纳的参考值，是否与调用方期望的参考值一致。**
为此它不需要知道业务流量是什么。

## 边界

| 负责 | 不负责 |
| --- | --- |
| 生成探测标识与请求头 | 发送业务请求 |
| 按标识采集全部证明结果 | 代理或转发流量 |
| 加载参考值（本地容器或在线服务） | 判断业务类型、路径或凭据 |
| 逐条对比并输出结构化报告 | 与本地反向代理共享状态 |

调用方自己发请求，只向本库索取请求头，之后把标识交回来做采集与对比。

## 用法

```rust,no_run
use trace_recheck::{CollectOptions, InfravsClient, TraceSession};

# fn main() -> Result<(), Box<dyn std::error::Error>> {
let session = TraceSession::new()?;
let header = session.header();
// 把 header.name / header.value 附加到调用方自己的请求上，然后发出该请求。
println!("{}: {}", header.name, header.value);

let client = InfravsClient::new("http://127.0.0.1:3893", "api-key");
let ears = client.collect(&session.nonce_hex(), &CollectOptions::default())?;
println!("collected {} result(s)", ears.len());
# Ok(())
# }
```

加载参考值并对比：

```rust,no_run
use trace_recheck::{
    compare, load_references, CompareOptions, ReferenceSource,
};

# fn main() -> Result<(), Box<dyn std::error::Error>> {
# let ears = Vec::new();
let references = load_references(
    &ReferenceSource::Bundle {
        path: "reference-bundle.tar.gz".into(),
    },
    &ears,
)?;
let report = compare(
    &"0".repeat(64),
    &ears,
    &references,
    &CompareOptions::default(),
)?;
println!("{}", report.to_json_pretty()?);
# Ok(())
# }
```

## 判定语义

对比使用本次已加载的全部参考值，按证明值与参考值的五态矩阵产出判断：

- 证明值有 + 参考值有：按 `claim_matched`、`reference_matched`、`self_matched` 判为一致或度量/参考值/自检不一致；
- 证明值有 + 参考值无：判为 `missing_reference`（非授权项，计入失败）；
- 证明值无 + 参考值有：判为 `missing_claim`（缺失核验项，不计入失败）；
- 证明值无 + 参考值无：无，不产出行。

只有一致、缺失核验项与不参与离线复核时，整体判定为 `pass`；出现任意不一致（含非授权项）则为 `fail`。
参考值多于证明值时不视为失败；固定忽略的 `platform/hypercvm` 与 `host/pcr-baseline` 在两侧都不参与对比。

应用层参考值按 `app_name` 匹配：参考值 `class_id` 首段应用名必须与该跳 `app_name` 相同才参与对比，不同应用名条目不产出对比行也不计为缺失核验项；平台层、宿主层与 GPU 层不按 `app_name` 过滤。
GPU 层仅在证明结果包含观测设备时显示：观测设备型号无参考值判非授权项；参考值 GPU 型号无对应观测设备时不产出缺失核验项行，且不显示 GPU 层。

`reference_matched` 单列的原因：度量一致而参考值不一致，说明集群更换了参考值，
而不是机器发生了变化，这与「度量不一致」是不同结论。

覆盖度独立于判定。调用方声明期望 hop 数时，观测数不足会判为 `incomplete`；
未声明时只报告观测数量，不推断完整性。

## 信任边界

本实现**不做签名校验**：参考值与证明结果都只解码、不验签，报告固定标注
`verified: false`，并输出 `signature_not_checked` 诊断。结论的可信度取决于
参考值来源本身是否可信。
