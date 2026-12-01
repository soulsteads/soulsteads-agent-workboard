//! MCP stdio transport: one JSON-RPC message per line, no stdout diagnostics.
use crate::{Command, Store, redact_leases};
use serde_json::{Value, json};
use std::io::{self, BufRead, Read, Write};

const MODERN_PROTOCOL: &str = "2026-07-28";
const LEGACY_PROTOCOLS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const META_CLIENT: &str = "io.modelcontextprotocol/clientInfo";
const MAX_FRAME: u64 = 8 * 1024 * 1024;
const INSTRUCTIONS: &str = "Use workboard_execute for all operations. Register the configured actor before mutations. Discover command variants in inputSchema. Read revisions before editing; retain lease tokens from claims. This server coordinates trusted local agents.";

fn supported_versions() -> impl Iterator<Item = &'static str> {
    std::iter::once(MODERN_PROTOCOL).chain(LEGACY_PROTOCOLS.iter().copied())
}

fn server_info() -> Value {
    json!({"name":"soulsteads-agent-workboard","version":env!("CARGO_PKG_VERSION")})
}

fn capabilities() -> Value {
    json!({"tools":{"listChanged":false},"resources":{"subscribe":false,"listChanged":false},"prompts":{"listChanged":false}})
}

pub fn command_schema() -> Value {
    let mut schema = serde_json::to_value(schemars::schema_for!(Command)).expect("static schema");
    schema["type"] = json!("object");
    schema
}
/// The tool accepts the command object plus an optional `idempotency_key`. Every
/// command variant rejects unknown fields, so the key is added to each of them.
fn tool_schema() -> Value {
    let mut schema = command_schema();
    let key = json!({"type":"string","minLength":1,"maxLength":128,"pattern":"^[A-Za-z0-9_.:-]+$","description":"Optional. Retrying a mutation with the same key and arguments returns the original result with replayed:true instead of applying it twice. Reusing a key for a different command is a conflict. Keys last 24 hours and are scoped to the acting agent."});
    if let Some(variants) = schema.get_mut("oneOf").and_then(Value::as_array_mut) {
        for variant in variants {
            if let Some(properties) = variant.get_mut("properties").and_then(Value::as_object_mut) {
                properties.insert("idempotency_key".into(), key.clone());
            }
        }
    }
    // Some harnesses construct tool arguments from top-level properties and
    // otherwise send {} for a tagged union. Advertise the union there as well;
    // keep oneOf authoritative for required fields and per-operation rejection.
    let mut fields = std::collections::BTreeMap::<String, Vec<Value>>::new();
    if let Some(variants) = schema["oneOf"].as_array() {
        for variant in variants {
            for (name, value) in variant["properties"]
                .as_object()
                .expect("command properties")
            {
                let choices = fields.entry(name.clone()).or_default();
                if !choices.contains(value) {
                    choices.push(value.clone());
                }
            }
        }
    }
    let properties: serde_json::Map<String, Value> = fields
        .into_iter()
        .map(|(name, choices)| {
            let value = if choices.len() == 1 {
                choices[0].clone()
            } else {
                json!({"anyOf":choices})
            };
            (name, value)
        })
        .collect();
    schema["properties"] = json!(properties);
    schema["required"] = json!(["op"]);
    schema
}
fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn modern_request(method: &str, params: &Value) -> bool {
    let meta = &params["_meta"];
    method == "server/discover"
        || [META_VERSION, META_CAPABILITIES, META_CLIENT]
            .iter()
            .any(|key| meta.get(*key).is_some())
}

fn validate_modern_request(id: &Value, method: &str, params: &Value) -> Option<Value> {
    let meta = &params["_meta"];
    let Some(version) = meta[META_VERSION].as_str() else {
        return Some(rpc_error(
            id.clone(),
            -32602,
            "protocol version required in _meta",
        ));
    };
    if version != MODERN_PROTOCOL {
        if LEGACY_PROTOCOLS.contains(&version) {
            return Some(rpc_error(
                id.clone(),
                -32602,
                "use initialize for legacy MCP",
            ));
        }
        let mut error = rpc_error(id.clone(), -32022, "Unsupported protocol version");
        error["error"]["data"] =
            json!({"requested":version,"supported":supported_versions().collect::<Vec<_>>()});
        return Some(error);
    }
    if !meta[META_CAPABILITIES].is_object()
        || meta
            .get(META_CLIENT)
            .is_some_and(|info| !info["name"].is_string() || !info["version"].is_string())
    {
        return Some(rpc_error(id.clone(), -32602, "invalid client metadata"));
    }
    if method == "initialize" {
        return Some(rpc_error(
            id.clone(),
            -32601,
            "initialize is not supported for this revision",
        ));
    }
    None
}

fn rpc_result(id: Value, method: &str, modern: bool, mut result: Value) -> Value {
    if modern {
        result["resultType"] = json!("complete");
        if matches!(
            method,
            "server/discover"
                | "tools/list"
                | "prompts/list"
                | "resources/list"
                | "resources/templates/list"
                | "resources/read"
        ) {
            result["ttlMs"] = json!(0);
            result["cacheScope"] = json!("private");
        }
    }
    json!({"jsonrpc":"2.0","id":id,"result":result})
}

fn tool_result(result: Result<(Value, bool), crate::Error>) -> Value {
    match result {
        Ok((value, replayed)) => {
            let mut structured = json!({"result":value});
            if replayed {
                structured["replayed"] = json!(true);
            }
            json!({"content":[{"type":"text","text":value.to_string()}],"structuredContent":structured,"isError":false})
        }
        Err(error) => {
            json!({"content":[{"type":"text","text":error.json().to_string()}],"structuredContent":{"error":error.json()},"isError":true})
        }
    }
}
fn resource(uri: &str, value: Value) -> Value {
    json!({"contents":[{"uri":uri,"mimeType":"application/json","text":value.to_string()}]})
}

fn resource_not_found(id: Value, modern: bool, uri: &str, legacy_message: &str) -> Value {
    if modern {
        let mut error = rpc_error(id, -32602, "Resource not found");
        error["error"]["data"] = json!({"uri":uri});
        error
    } else {
        rpc_error(id, -32002, legacy_message)
    }
}

pub struct Server {
    store: Store,
    actor: String,
    initialized: bool,
    api_key: Option<String>,
}
impl Server {
    pub fn new(store: Store, actor: String) -> Self {
        Self {
            store,
            actor,
            initialized: false,
            api_key: None,
        }
    }
    pub fn with_api_key(mut self, api_key: Option<String>) -> Self {
        self.api_key = api_key;
        self
    }
    /// Notifications never produce a response. Invalid requests preserve JSON-RPC errors.
    pub fn handle(&mut self, request: Value) -> Option<Value> {
        let id = request.get("id").cloned();
        let method = request.get("method").and_then(Value::as_str);
        if !request.is_object()
            || request.get("jsonrpc") != Some(&json!("2.0"))
            || method.is_none()
            || id
                .as_ref()
                .is_some_and(|id| !id.is_string() && !id.is_number())
            || request
                .get("params")
                .is_some_and(|p| !p.is_object() && !p.is_array())
        {
            return Some(rpc_error(
                id.filter(|v| v.is_string() || v.is_number())
                    .unwrap_or(Value::Null),
                -32600,
                "invalid JSON-RPC request",
            ));
        }
        let method = method.expect("checked");
        let id = id?;
        if let Some(key) = &self.api_key {
            match self.store.authenticate(key) {
                Ok(Some(agent)) => self.actor = agent.id,
                Ok(None) => {
                    return Some(rpc_error(
                        id,
                        -32001,
                        "API key is invalid, revoked, or belongs to an inactive agent",
                    ));
                }
                Err(_) => return Some(rpc_error(id, -32603, "authentication unavailable")),
            }
        }
        let params = request.get("params").cloned().unwrap_or(json!({}));
        // Modern admission is request-local; legacy commands still require the
        // old handshake. Neither metadata nor discovery grants actor authority.
        let modern = modern_request(method, &params);
        if modern && let Some(error) = validate_modern_request(&id, method, &params) {
            return Some(error);
        }
        let result = match method {
            "server/discover" => json!({
                "supportedVersions": supported_versions().collect::<Vec<_>>(),
                "capabilities": capabilities(),
                "_meta": {"io.modelcontextprotocol/serverInfo":server_info()},
                "instructions": INSTRUCTIONS,
            }),
            "initialize" => {
                if self.initialized {
                    return Some(rpc_error(id, -32600, "already initialized"));
                }
                if !params.get("clientInfo").is_some_and(Value::is_object)
                    || !params.get("capabilities").is_some_and(Value::is_object)
                    || !params.get("protocolVersion").is_some_and(Value::is_string)
                {
                    return Some(rpc_error(
                        id,
                        -32602,
                        "initialize requires protocolVersion, capabilities and clientInfo",
                    ));
                }
                let requested = params["protocolVersion"].as_str().expect("checked");
                let protocol = if LEGACY_PROTOCOLS.contains(&requested) {
                    requested
                } else {
                    LEGACY_PROTOCOLS[0]
                };
                self.initialized = true;
                json!({"protocolVersion":protocol,"capabilities":capabilities(),"serverInfo":server_info(),"instructions":INSTRUCTIONS})
            }
            "ping" => json!({}),
            _ if !modern && !self.initialized => {
                return Some(rpc_error(id, -32002, "initialize first"));
            }
            "tools/list" => {
                json!({"tools":[{"name":"workboard_execute","description":"Manage agent projects, epics, stories, tasks, bugs, subtasks, spikes, dependencies, assignments, state transitions, atomic leased claims, comments, events, boards and sprints. All mutations are attributed to the server's configured actor. Issue edits require expected_revision. Inspect the op alternatives in this schema.","inputSchema":tool_schema(),"annotations":{"readOnlyHint":false,"destructiveHint":true,"idempotentHint":false,"openWorldHint":false}}]})
            }
            "tools/call" => {
                if params.get("name").and_then(Value::as_str) != Some("workboard_execute") {
                    return Some(rpc_error(id, -32602, "unknown tool"));
                }
                let mut arguments = params.get("arguments").cloned().unwrap_or(json!({}));
                let idempotency_key = match arguments
                    .as_object_mut()
                    .and_then(|o| o.remove("idempotency_key"))
                {
                    None => None,
                    Some(Value::String(key)) => Some(key),
                    Some(_) => {
                        return Some(rpc_result(
                            id,
                            method,
                            modern,
                            tool_result(Err(crate::Error::Invalid(
                                "idempotency_key must be a string".into(),
                            ))),
                        ));
                    }
                };
                match serde_json::from_value::<Command>(arguments) {
                    Ok(command) => {
                        if self.api_key.is_some() && command.is_operator_only() {
                            return Some(rpc_error(
                                id,
                                -32001,
                                "key and webhook administration requires local operator mode",
                            ));
                        }
                        tool_result(self.store.execute_idempotent(
                            &self.actor,
                            idempotency_key.as_deref(),
                            command,
                        ))
                    }
                    Err(error) => tool_result(Err(crate::Error::Invalid(error.to_string()))),
                }
            }
            "resources/list" => {
                json!({"resources":[{"uri":"workboard://workflow","name":"Issue workflow","mimeType":"application/json"},{"uri":"workboard://projects","name":"Projects","mimeType":"application/json"},{"uri":"workboard://agents","name":"Agents","mimeType":"application/json"}]})
            }
            "resources/templates/list" => {
                json!({"resourceTemplates":[{"uriTemplate":"workboard://issues/{key}","name":"Issue context","mimeType":"application/json"},{"uriTemplate":"workboard://projects/{key}/board","name":"Project board","mimeType":"application/json"}]})
            }
            "resources/read" => {
                let Some(uri) = params.get("uri").and_then(Value::as_str) else {
                    return Some(rpc_error(id, -32602, "uri required"));
                };
                let command = match uri {
                    "workboard://workflow" => Some(Command::Workflow {}),
                    "workboard://projects" => Some(Command::ProjectList {}),
                    "workboard://agents" => Some(Command::AgentList {}),
                    _ => {
                        if let Some(key) = uri
                            .strip_prefix("workboard://issues/")
                            .filter(|s| !s.is_empty() && !s.contains('/'))
                        {
                            Some(Command::IssueGet { key: key.into() })
                        } else {
                            uri.strip_prefix("workboard://projects/")
                                .and_then(|s| s.strip_suffix("/board"))
                                .filter(|s| !s.is_empty() && !s.contains('/'))
                                .map(|key| Command::Board {
                                    project: key.into(),
                                    sprint: None,
                                })
                        }
                    }
                };
                let Some(c) = command else {
                    return Some(resource_not_found(id, modern, uri, "resource not found"));
                };
                match self.store.execute(&self.actor, c) {
                    Ok(mut v) => {
                        redact_leases(&mut v);
                        resource(uri, v)
                    }
                    Err(e) if e.code() == "not_found" => {
                        return Some(resource_not_found(id, modern, uri, &e.to_string()));
                    }
                    Err(e) => return Some(rpc_error(id, -32603, &e.to_string())),
                }
            }
            "prompts/list" => {
                json!({"prompts":[{"name":"work-issue","description":"Claim and complete work safely with revisions and leases","arguments":[{"name":"project","description":"Project key","required":true}]}]})
            }
            "prompts/get" => {
                if params.get("name").and_then(Value::as_str) != Some("work-issue") {
                    return Some(rpc_error(id, -32602, "unknown prompt"));
                }
                let Some(project) = params.pointer("/arguments/project").and_then(Value::as_str)
                else {
                    return Some(rpc_error(id, -32602, "project argument required"));
                };
                json!({"description":"Agent work loop","messages":[{"role":"user","content":{"type":"text","text":format!("Work on project {project}. Inspect the board and claim a ready issue using issue_claim. If claimed is null, report no available work. Read full issue context, linked dependencies and acceptance criteria. Retain the claim token, heartbeat before expiry, and use the latest revision and lease_token for edits/transitions. Use issue_submit with evidence references and current lease to enter in_review; a different actor must issue_review the submission before issue_transition to done. Workboard records review, not external outcome verification. Release interrupted work; never submit work with an expired or revoked token. Use events for handoff context.")}}]})
            }
            _ => return Some(rpc_error(id, -32601, "method not found")),
        };
        Some(rpc_result(id, method, modern, result))
    }
}

pub fn serve(reader: impl BufRead, mut writer: impl Write, mut server: Server) -> io::Result<()> {
    let mut reader = reader;
    loop {
        let mut frame = Vec::new();
        let count = (&mut reader)
            .take(MAX_FRAME + 1)
            .read_until(b'\n', &mut frame)?;
        if count == 0 {
            break;
        }
        if count as u64 > MAX_FRAME {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "MCP frame exceeds 8 MiB",
            ));
        }
        if frame.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let response = match serde_json::from_slice(&frame) {
            Ok(request) => server.handle(request),
            Err(_) => Some(rpc_error(Value::Null, -32700, "parse error")),
        };
        if let Some(response) = response {
            serde_json::to_writer(&mut writer, &response)?;
            writer.write_all(b"\n")?;
            writer.flush()?;
        }
    }
    Ok(())
}
