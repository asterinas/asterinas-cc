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

每条参考值产生一行结论，同时给出四个判断：

- `claim_matched`：观测值是否等于本地期望值；
- `reference_matched`：集群采纳的期望值是否等于本地期望值；
- `self_matched`：证明结果自称的结论是否等于重算结论；
- `missing_claim`：本地有参考值，但证明结果没有对应核验项。

`reference_matched` 单列的原因：度量一致而参考值不一致，说明集群更换了参考值，
而不是机器发生了变化，这与「度量不一致」是不同结论。

覆盖度独立于判定。调用方声明期望 hop 数时，观测数不足会判为 `incomplete`；
未声明时只报告观测数量，不推断完整性。

## 信任边界

本实现**不做签名校验**：参考值与证明结果都只解码、不验签，报告固定标注
`verified: false`，并输出 `signature_not_checked` 诊断。结论的可信度取决于
参考值来源本身是否可信。
