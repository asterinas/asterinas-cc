//! Bounded passive observation of HTTP inference responses. Never stores content.
use serde_json::Value;
use std::time::Instant;

const MAX_HEAD: usize = 64 * 1024;
const MAX_EVENT: usize = 1024 * 1024;

#[derive(Debug)]
pub struct ObservedResponse {
    pub timing_observed: bool,
    pub rate_output_issue: Option<String>,
    pub output_reasoning_tokens: Option<i64>,
    pub first_output_ms: Option<i64>,
    pub last_output_ms: Option<i64>,
    pub status: String,
    pub http_status: Option<u16>,
    pub upstream_request_id: Option<String>,
    pub upstream_response_id: Option<String>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Debug)]
enum ChunkState {
    Size,
    Data(usize),
    DataCrlf,
    Trailer,
    Done,
}

pub struct ResponseObserver {
    visible_generation: u64,
    usage_generation: Option<u64>,
    rate_output_issue: Option<&'static str>,
    responses_output_index: Option<u64>,
    responses_item_id: Option<String>,
    output_reasoning_tokens: Option<i64>,
    observed_from: Instant,
    first_output_ms: Option<i64>,
    last_output_ms: Option<i64>,
    protocol: String,
    stream: bool,
    header: Vec<u8>,
    header_done: bool,
    status: Option<u16>,
    upstream_request_id: Option<String>,
    upstream_response_id: Option<String>,
    credentials: Vec<String>,
    chunked: bool,
    content_length: Option<usize>,
    body_seen: usize,
    chunk_state: ChunkState,
    chunk_buffer: Vec<u8>,
    event_buffer: Vec<u8>,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    message_input: Option<i64>,
    message_cache_read: Option<i64>,
    message_cache_create: Option<i64>,
    terminal: bool,
    failed_event: bool,
    upstream_error_code: Option<String>,
    upstream_error_type: Option<String>,
    unavailable: bool,
}

impl ResponseObserver {
    pub fn protocol_name(&self) -> &str {
        &self.protocol
    }
    pub fn protect_credentials(&mut self, values: Vec<String>) {
        self.credentials = values;
    }
    pub fn new(protocol: &str, stream: bool) -> Self {
        Self::new_at(protocol, stream, Instant::now())
    }
    pub fn new_at(protocol: &str, stream: bool, started_at: Instant) -> Self {
        Self {
            visible_generation: 0,
            usage_generation: None,
            rate_output_issue: None,
            responses_output_index: None,
            responses_item_id: None,
            output_reasoning_tokens: None,
            observed_from: started_at,
            first_output_ms: None,
            last_output_ms: None,
            protocol: protocol.into(),
            stream,
            header: Vec::new(),
            header_done: false,
            status: None,
            upstream_request_id: None,
            upstream_response_id: None,
            credentials: Vec::new(),
            chunked: false,
            content_length: None,
            body_seen: 0,
            chunk_state: ChunkState::Size,
            chunk_buffer: Vec::new(),
            event_buffer: Vec::new(),
            input_tokens: None,
            output_tokens: None,
            message_input: None,
            message_cache_read: None,
            message_cache_create: None,
            terminal: false,
            failed_event: false,
            upstream_error_code: None,
            upstream_error_type: None,
            unavailable: false,
        }
    }
    pub fn feed(&mut self, bytes: &[u8]) {
        if self.unavailable {
            return;
        }
        if !self.header_done {
            if self.header.len().saturating_add(bytes.len()) > MAX_HEAD + bytes.len() {
                self.unavailable = true;
                return;
            }
            self.header.extend_from_slice(bytes);
            let Some(end) = self.header.windows(4).position(|w| w == b"\r\n\r\n") else {
                if self.header.len() > MAX_HEAD {
                    self.unavailable = true;
                }
                return;
            };
            if end > MAX_HEAD {
                self.unavailable = true;
                return;
            }
            let head = String::from_utf8_lossy(&self.header[..end]);
            self.status = head
                .lines()
                .next()
                .and_then(|s| s.split_whitespace().nth(1))
                .and_then(|s| s.parse().ok());
            if self
                .status
                .is_some_and(|status| (100..200).contains(&status) && status != 101)
            {
                let rest = self.header.split_off(end + 4);
                self.header.clear();
                self.status = None;
                self.feed(&rest);
                return;
            }
            for line in head.lines().skip(1) {
                if let Some((k, v)) = line.split_once(':') {
                    if k.eq_ignore_ascii_case("transfer-encoding")
                        && v.split(',')
                            .any(|s| s.trim().eq_ignore_ascii_case("chunked"))
                    {
                        self.chunked = true;
                    }
                    if k.eq_ignore_ascii_case("content-length") {
                        self.content_length = v.trim().parse().ok();
                    }
                    if k.eq_ignore_ascii_case("x-request-id") {
                        let id = v.trim();
                        let safe = !id.is_empty()
                            && id.len() <= 128
                            && id
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || b"-_.:".contains(&c));
                        let leaks_credential = self
                            .credentials
                            .iter()
                            .any(|secret| !secret.is_empty() && id.contains(secret));
                        if safe && !leaks_credential {
                            self.upstream_request_id = Some(id.to_string());
                        }
                    }
                    if k.eq_ignore_ascii_case("content-encoding")
                        && !v.trim().eq_ignore_ascii_case("identity")
                    {
                        self.unavailable = true;
                    }
                }
            }
            self.header_done = true;
            let rest = self.header.split_off(end + 4);
            self.header.clear();
            if !self.unavailable {
                self.feed_body_wire(&rest);
            }
        } else {
            self.feed_body_wire(bytes);
        }
    }
    fn feed_body_wire(&mut self, bytes: &[u8]) {
        if self.unavailable {
            return;
        }
        if !self.chunked {
            self.apply_body(bytes);
            return;
        }
        if self.chunk_buffer.len().saturating_add(bytes.len()) > MAX_EVENT {
            self.unavailable = true;
            self.chunk_buffer.clear();
            return;
        }
        self.chunk_buffer.extend_from_slice(bytes);
        loop {
            match self.chunk_state {
                ChunkState::Size => {
                    let Some(i) = self.chunk_buffer.windows(2).position(|w| w == b"\r\n") else {
                        break;
                    };
                    let text = String::from_utf8_lossy(&self.chunk_buffer[..i]);
                    let Ok(n) =
                        usize::from_str_radix(text.split(';').next().unwrap_or("").trim(), 16)
                    else {
                        self.unavailable = true;
                        break;
                    };
                    self.chunk_buffer.drain(..i + 2);
                    self.chunk_state = if n == 0 {
                        ChunkState::Trailer
                    } else {
                        ChunkState::Data(n)
                    };
                }
                ChunkState::Data(left) => {
                    if self.chunk_buffer.is_empty() {
                        break;
                    }
                    let n = left.min(self.chunk_buffer.len());
                    let data: Vec<u8> = self.chunk_buffer.drain(..n).collect();
                    self.apply_body(&data);
                    self.chunk_state = if n == left {
                        ChunkState::DataCrlf
                    } else {
                        ChunkState::Data(left - n)
                    };
                    if self.unavailable {
                        break;
                    }
                }
                ChunkState::DataCrlf => {
                    if self.chunk_buffer.len() < 2 {
                        break;
                    }
                    if &self.chunk_buffer[..2] != b"\r\n" {
                        self.unavailable = true;
                        break;
                    }
                    self.chunk_buffer.drain(..2);
                    self.chunk_state = ChunkState::Size;
                }
                ChunkState::Trailer => {
                    if self.chunk_buffer.starts_with(b"\r\n") {
                        self.chunk_buffer.drain(..2);
                        self.chunk_state = ChunkState::Done;
                    } else if let Some(i) =
                        self.chunk_buffer.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        self.chunk_buffer.drain(..i + 4);
                        self.chunk_state = ChunkState::Done;
                    } else {
                        break;
                    }
                }
                ChunkState::Done => break,
            }
        }
    }
    fn apply_body(&mut self, bytes: &[u8]) {
        self.body_seen = self.body_seen.saturating_add(bytes.len());
        if self.event_buffer.len().saturating_add(bytes.len()) > MAX_EVENT {
            self.unavailable = true;
            self.event_buffer.clear();
            return;
        }
        self.event_buffer.extend_from_slice(bytes);
        if self.stream && !self.status.is_some_and(|s| !(200..300).contains(&s)) {
            loop {
                let mut end = None;
                for i in 0..self.event_buffer.len().saturating_sub(1) {
                    if self.event_buffer[i..].starts_with(b"\n\n") {
                        end = Some((i, 2));
                        break;
                    }
                    if self.event_buffer[i..].starts_with(b"\r\n\r\n") {
                        end = Some((i, 4));
                        break;
                    }
                }
                let Some((i, n)) = end else { break };
                let event: Vec<u8> = self.event_buffer.drain(..i + n).collect();
                self.parse_sse(&event[..i]);
            }
        }
    }
    fn parse_sse(&mut self, event: &[u8]) {
        let text = String::from_utf8_lossy(event);
        let data = text
            .lines()
            .filter_map(|line| {
                line.strip_prefix("data:")
                    .map(|s| s.strip_prefix(' ').unwrap_or(s))
            })
            .collect::<Vec<_>>()
            .join("\n");
        if data == "[DONE]" {
            if self.protocol == "chat_completions" {
                self.terminal = true;
            }
            return;
        }
        if data.is_empty() {
            return;
        }
        let Ok(value) = serde_json::from_str::<Value>(&data) else {
            self.unavailable = true;
            return;
        };
        let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
        let nonempty = |v: Option<&Value>| v.and_then(Value::as_str).is_some_and(|s| !s.is_empty());
        if self.protocol == "responses"
            && matches!(
                kind,
                "response.output_text.delta"
                    | "response.reasoning_text.delta"
                    | "response.reasoning_summary_text.delta"
            )
            && nonempty(value.get("delta"))
        {
            if kind != "response.output_text.delta" {
                self.note_rate_issue("reasoning_unverified");
            }
            match value.get("output_index").and_then(Value::as_u64) {
                Some(index) => {
                    if self
                        .responses_output_index
                        .is_some_and(|current| current != index)
                    {
                        self.note_rate_issue("multiple_outputs");
                    }
                    self.responses_output_index = Some(index);
                }
                None => self.note_rate_issue("output_identity_unverified"),
            }
            if let Some(raw) = value.get("item_id") {
                match raw.as_str().filter(|id| !id.is_empty() && id.len() <= 256) {
                    Some(id) => {
                        if self
                            .responses_item_id
                            .as_deref()
                            .is_some_and(|current| current != id)
                        {
                            self.note_rate_issue("multiple_outputs");
                        }
                        self.responses_item_id = Some(id.to_owned());
                    }
                    None => self.note_rate_issue("output_identity_unverified"),
                }
            }
        }
        if self.protocol == "chat_completions" {
            if let Some(choices) = value.get("choices").and_then(Value::as_array) {
                if choices.len() > 1 {
                    self.note_rate_issue("multiple_outputs");
                }
                for choice in choices {
                    if choice
                        .get("index")
                        .and_then(Value::as_u64)
                        .is_some_and(|index| index != 0)
                    {
                        self.note_rate_issue("multiple_outputs");
                    }
                    if let Some(delta) = choice.get("delta").and_then(Value::as_object) {
                        let has_content = ["content", "reasoning", "reasoning_content"]
                            .iter()
                            .any(|key| nonempty(delta.get(*key)));
                        if ["reasoning", "reasoning_content"]
                            .iter()
                            .any(|key| nonempty(delta.get(*key)))
                        {
                            self.note_rate_issue("reasoning_unverified");
                        }
                        if ["content", "reasoning", "reasoning_content"]
                            .iter()
                            .any(|key| {
                                delta
                                    .get(*key)
                                    .is_some_and(|v| !v.is_null() && !v.is_string())
                            })
                        {
                            self.note_rate_issue("unobserved_output");
                        }
                        if has_content && choice.get("index").and_then(Value::as_u64).is_none() {
                            self.note_rate_issue("output_identity_unverified");
                        }
                        if delta
                            .get("tool_calls")
                            .and_then(Value::as_array)
                            .is_some_and(|items| !items.is_empty())
                            || delta.get("function_call").is_some_and(|v| !v.is_null())
                        {
                            self.note_rate_issue("tool_output");
                        }
                        for (key, value) in delta {
                            if !matches!(
                                key.as_str(),
                                "role"
                                    | "content"
                                    | "reasoning"
                                    | "reasoning_content"
                                    | "tool_calls"
                                    | "function_call"
                            ) && !value.is_null()
                            {
                                self.note_rate_issue("unobserved_output");
                            }
                        }
                    } else if choice.get("delta").is_some_and(|v| !v.is_null()) {
                        self.note_rate_issue("unobserved_output");
                    }
                }
            }
        }
        if self.protocol == "responses" {
            if kind == "response.function_call_arguments.delta" {
                self.note_rate_issue("tool_output");
            } else if kind.ends_with(".delta")
                && !matches!(
                    kind,
                    "response.output_text.delta"
                        | "response.reasoning_text.delta"
                        | "response.reasoning_summary_text.delta"
                )
            {
                self.note_rate_issue("unobserved_output");
            }
            if matches!(
                kind,
                "response.output_item.added" | "response.output_item.done"
            ) {
                match value.pointer("/item/type").and_then(Value::as_str) {
                    Some("function_call" | "computer_call" | "web_search_call") => {
                        self.note_rate_issue("tool_output")
                    }
                    Some("message" | "reasoning") => {}
                    _ => self.note_rate_issue("unobserved_output"),
                }
                if value
                    .pointer("/item/encrypted_content")
                    .and_then(Value::as_str)
                    .is_some_and(|v| !v.is_empty())
                {
                    self.note_rate_issue("hidden_reasoning");
                }
            }
        }
        if self.protocol == "messages" {
            if kind == "content_block_start" {
                match value.pointer("/content_block/type").and_then(Value::as_str) {
                    Some("tool_use" | "server_tool_use") => self.note_rate_issue("tool_output"),
                    Some("redacted_thinking") => self.note_rate_issue("hidden_reasoning"),
                    Some("text" | "thinking") => {}
                    _ => self.note_rate_issue("unobserved_output"),
                }
            }
            if kind == "content_block_delta" {
                match value.pointer("/delta/type").and_then(Value::as_str) {
                    Some("input_json_delta") => self.note_rate_issue("tool_output"),
                    Some("text_delta" | "thinking_delta" | "signature_delta") => {}
                    _ => self.note_rate_issue("unobserved_output"),
                }
            }
        }
        let nonempty = |v: Option<&Value>| v.and_then(Value::as_str).is_some_and(|s| !s.is_empty());
        let visible = match self.protocol.as_str() {
            "chat_completions" => {
                value
                    .get("choices")
                    .and_then(Value::as_array)
                    .is_some_and(|choices| {
                        choices.iter().any(|choice| {
                            let delta = choice.get("delta");
                            nonempty(delta.and_then(|d| d.get("content")))
                                || nonempty(delta.and_then(|d| d.get("reasoning")))
                                || nonempty(delta.and_then(|d| d.get("reasoning_content")))
                        })
                    })
            }
            "messages" if kind == "content_block_delta" => {
                let delta = value.get("delta");
                match delta.and_then(|d| d.get("type")).and_then(Value::as_str) {
                    Some("text_delta") => nonempty(delta.and_then(|d| d.get("text"))),
                    Some("thinking_delta") => nonempty(delta.and_then(|d| d.get("thinking"))),
                    _ => false,
                }
            }
            "responses"
                if matches!(
                    kind,
                    "response.output_text.delta"
                        | "response.reasoning_text.delta"
                        | "response.reasoning_summary_text.delta"
                ) =>
            {
                nonempty(value.get("delta"))
            }
            _ => false,
        };
        if visible {
            self.visible_generation = self.visible_generation.saturating_add(1);
            let elapsed = self
                .observed_from
                .elapsed()
                .as_millis()
                .min(i64::MAX as u128) as i64;
            self.first_output_ms.get_or_insert(elapsed);
            self.last_output_ms = Some(elapsed);
        }
        let response_id = match self.protocol.as_str() {
            "chat_completions" => value.get("id"),
            "messages" if kind == "message_start" => value.pointer("/message/id"),
            "responses" => value.pointer("/response/id"),
            _ => None,
        };
        if let Some(id) = response_id.and_then(Value::as_str) {
            self.capture_response_id(id);
        }
        if kind == "error"
            || kind == "response.failed"
            || value.get("error").is_some_and(|v| !v.is_null())
        {
            self.failed_event = true;
            self.capture_error(&value);
        }
        if (self.protocol == "messages" && kind == "message_stop")
            || (self.protocol == "responses"
                && (kind == "response.completed"
                    || (kind == "response.incomplete"
                        && value
                            .pointer("/response/incomplete_details/reason")
                            .and_then(Value::as_str)
                            == Some("max_output_tokens"))))
        {
            self.terminal = true;
        }
        let usage = match self.protocol.as_str() {
            "chat_completions" => value.get("usage"),
            "messages" if kind == "message_start" => value.pointer("/message/usage"),
            "messages" if kind == "message_delta" => value.get("usage"),
            "responses" if kind == "response.completed" || kind == "response.incomplete" => {
                value.pointer("/response/usage")
            }
            _ => None,
        };
        if let Some(usage) = usage {
            // message_start.output_tokens is a protocol placeholder, not observed output usage.
            if self.protocol == "messages" && kind == "message_start" {
                self.apply_message_input_usage(usage);
                return;
            }
            self.apply_usage(usage);
        }
    }
    fn note_rate_issue(&mut self, issue: &'static str) {
        let rank = |v: &str| match v {
            "hidden_reasoning" => 4,
            "tool_output" => 3,
            "multiple_outputs" => 2,
            _ => 1,
        };
        if self
            .rate_output_issue
            .is_none_or(|old| rank(issue) > rank(old))
        {
            self.rate_output_issue = Some(issue);
        }
    }
    fn capture_error(&mut self, value: &Value) {
        let error = value
            .get("error")
            .filter(|v| v.is_object())
            .unwrap_or(value);
        let code = error.get("code").and_then(|v| {
            v.as_i64()
                .filter(|n| (0..=999999).contains(n))
                .map(|n| n.to_string())
                .or_else(|| {
                    v.as_str()
                        .filter(|s| {
                            !s.is_empty() && s.len() <= 6 && s.bytes().all(|b| b.is_ascii_digit())
                        })
                        .map(str::to_owned)
                })
        });
        let kind = error.get("type").and_then(Value::as_str).filter(|s| {
            matches!(
                *s,
                "BadRequestError"
                    | "AuthenticationError"
                    | "PermissionDeniedError"
                    | "RateLimitError"
                    | "InternalServerError"
                    | "invalid_request_error"
                    | "authentication_error"
                    | "permission_error"
                    | "rate_limit_error"
                    | "overloaded_error"
                    | "api_error"
                    | "not_found_error"
                    | "server_error"
            )
        });
        if let Some(code) = code.filter(|v| {
            !self
                .credentials
                .iter()
                .any(|s| !s.is_empty() && v.contains(s))
        }) {
            self.upstream_error_code = Some(code);
        }
        if let Some(kind) = kind.filter(|v| {
            !self
                .credentials
                .iter()
                .any(|s| !s.is_empty() && v.contains(s))
        }) {
            self.upstream_error_type = Some(kind.to_string());
        }
    }
    fn capture_response_id(&mut self, id: &str) {
        let safe = !id.is_empty()
            && id.len() <= 128
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.:".contains(&c));
        let contains_credential = self
            .credentials
            .iter()
            .any(|secret| !secret.is_empty() && id.contains(secret));
        if safe && !contains_credential {
            self.upstream_response_id = Some(id.to_string());
        }
    }
    fn apply_usage(&mut self, usage: &Value) {
        let detail_key = match self.protocol.as_str() {
            "chat_completions" => "completion_tokens_details",
            "responses" => "output_tokens_details",
            _ => "",
        };
        let output_key = match self.protocol.as_str() {
            "chat_completions" => "completion_tokens",
            "responses" | "messages" => "output_tokens",
            _ => "",
        };
        if let Some(output) = usage.get(output_key) {
            self.output_tokens = output.as_i64().filter(|n| *n >= 0);
            self.usage_generation = self.output_tokens.map(|_| self.visible_generation);
            self.output_reasoning_tokens = if self.output_tokens.is_some() {
                usage
                    .get(detail_key)
                    .and_then(|v| v.get("reasoning_tokens"))
                    .and_then(Value::as_i64)
                    .filter(|n| *n >= 0)
            } else {
                None
            };
        }
        let val = |key: &str| usage.get(key).and_then(Value::as_i64).filter(|v| *v >= 0);
        match self.protocol.as_str() {
            "chat_completions" => {
                if let Some(n) = val("prompt_tokens") {
                    self.input_tokens = Some(n);
                }
                if let Some(n) = val("completion_tokens") {
                    self.output_tokens = Some(n);
                }
            }
            "messages" => {
                self.apply_message_input_usage(usage);
                if let Some(n) = val("output_tokens") {
                    self.output_tokens = Some(n);
                }
            }
            "responses" => {
                if let Some(n) = val("input_tokens") {
                    self.input_tokens = Some(n);
                }
                if let Some(n) = val("output_tokens") {
                    self.output_tokens = Some(n);
                }
            }
            _ => {}
        }
    }
    fn apply_message_input_usage(&mut self, usage: &Value) {
        let val = |key: &str| usage.get(key).and_then(Value::as_i64).filter(|n| *n >= 0);
        if let Some(n) = val("input_tokens") {
            self.message_input = Some(n);
        }
        if let Some(n) = val("cache_read_input_tokens") {
            self.message_cache_read = Some(n);
        }
        if let Some(n) = val("cache_creation_input_tokens") {
            self.message_cache_create = Some(n);
        }
        if let Some(n) = self.message_input {
            self.input_tokens = Some(
                n.saturating_add(self.message_cache_read.unwrap_or(0))
                    .saturating_add(self.message_cache_create.unwrap_or(0)),
            );
        }
    }
    /// The peer may keep the connection open after sending the complete response.
    pub(crate) fn is_framed_complete(&self) -> bool {
        self.header_done
            && if self.chunked {
                matches!(self.chunk_state, ChunkState::Done)
            } else {
                self.content_length
                    .is_some_and(|length| self.body_seen == length)
            }
    }

    pub fn finish(mut self, transport_ok: bool) -> ObservedResponse {
        let framed = if self.chunked {
            matches!(self.chunk_state, ChunkState::Done)
        } else {
            self.content_length.is_none_or(|n| self.body_seen == n)
        };
        let http_failure = self.status.is_some_and(|s| !(200..300).contains(&s));
        if (!self.stream || http_failure) && !self.unavailable && framed {
            match serde_json::from_slice::<Value>(&self.event_buffer) {
                Ok(value) => {
                    if http_failure {
                        self.capture_error(&value);
                    }
                    if let Some(id) = value.get("id").and_then(Value::as_str) {
                        self.capture_response_id(id);
                    }
                    if let Some(u) = value.get("usage") {
                        self.apply_usage(u);
                    }
                    if value.get("error").is_some_and(|v| !v.is_null())
                        || value.get("status").and_then(Value::as_str) == Some("failed")
                    {
                        self.failed_event = true;
                    }
                    let complete = match self.protocol.as_str() {
                        "chat_completions" => value
                            .get("choices")
                            .and_then(Value::as_array)
                            .is_some_and(|choices| {
                                !choices.is_empty()
                                    && choices.iter().all(|c| {
                                        c.get("finish_reason").and_then(Value::as_str).is_some()
                                    })
                            }),
                        "messages" => {
                            value.get("type").and_then(Value::as_str) == Some("message")
                                && value.get("stop_reason").and_then(Value::as_str).is_some()
                        }
                        "responses" => {
                            value.get("status").and_then(Value::as_str) == Some("completed")
                                || (value.get("status").and_then(Value::as_str)
                                    == Some("incomplete")
                                    && value
                                        .pointer("/incomplete_details/reason")
                                        .and_then(Value::as_str)
                                        == Some("max_output_tokens"))
                        }
                        _ => false,
                    };
                    if !complete && !self.failed_event {
                        self.unavailable = true;
                    }
                }
                Err(_) => self.unavailable = true,
            }
        }
        let (status, code, message) = if self.status.is_some_and(|s| !(200..300).contains(&s)) {
            (
                "failure",
                Some(
                    self.upstream_error_code
                        .clone()
                        .unwrap_or_else(|| "http_error".to_string()),
                ),
                Some(match &self.upstream_error_type {
                    Some(kind) => format!("上游返回 HTTP {}（{kind}）", self.status.unwrap()),
                    None => format!("上游返回 HTTP {}", self.status.unwrap()),
                }),
            )
        } else if self.failed_event {
            (
                "failure",
                Some("protocol_error".into()),
                Some("响应报告错误".into()),
            )
        } else if !transport_ok || !self.header_done {
            (
                "interrupted",
                Some("response_incomplete".into()),
                Some("响应未完整完成".into()),
            )
        } else if self.unavailable {
            (
                "unknown",
                Some("response_unobserved".into()),
                Some("响应无法解析，结果未知".into()),
            )
        } else if !framed || (self.stream && !self.terminal) {
            (
                "interrupted",
                Some("response_incomplete".into()),
                Some("响应缺少正常结束事件".into()),
            )
        } else {
            ("success", None, None)
        };
        if self
            .usage_generation
            .is_some_and(|seen| seen < self.visible_generation)
        {
            self.note_rate_issue("usage_before_last_output");
        }
        ObservedResponse {
            timing_observed: self.header_done
                && (self.status.is_some_and(|s| s >= 400) || !self.unavailable),
            output_reasoning_tokens: self.output_reasoning_tokens,
            rate_output_issue: self.rate_output_issue.map(str::to_owned),
            first_output_ms: self.first_output_ms,
            last_output_ms: self.last_output_ms,
            status: status.into(),
            http_status: self.status,
            upstream_request_id: self.upstream_request_id,
            upstream_response_id: self.upstream_response_id,
            input_tokens: self.input_tokens,
            output_tokens: self.output_tokens,
            error_code: code,
            error_message: message,
        }
    }
}
