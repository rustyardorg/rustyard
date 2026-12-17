//! `rustyard mcp`: a Model Context Protocol server on stdin and stdout, so
//! AI agents (Claude Code, Codex, Cursor, Zed) can search the registry and
//! install applications through Rustyard.
//!
//! JSON-RPC 2.0, one message per line. Synchronous and written on
//! `serde_json` alone: stdio MCP needs a handful of methods, and the official
//! SDK would bring an async runtime into a binary tuned for size.
//!
//! Installing goes through the same plan and checks as the CLI. The server
//! asks the user through the client (MCP elicitation) when the client can,
//! and otherwise relies on the client's own approval of the tool call. It
//! refuses what an agent should not do unattended: downloads without a
//! checksum, system installers and anything that needs administrator rights.
//! The user gets the command to run instead.

use crate::cli::{Ctx, local_detail};
use rustyard_core::install::{self, Plan, Progress};
use rustyard_core::receipts::{self, Method};
use rustyard_core::{Result, api, bail, oxidize, pathenv, search, self_update, version};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

/// Newest first. The first is offered when the client asks for one we do not know.
const PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

/// Registry refresh interval for a long-running server.
const SYNC_EVERY: Duration = Duration::from_secs(3600);

const INSTRUCTIONS: &str = "Rustyard is an app store for applications written in Rust. Use `search` with a program the user already uses (\"vscode\", \"grep\", \"Postman\") to find Rust alternatives, `info` for details and what installing would do on this computer, and `oxidize` to scan this computer for programs with a Rust alternative. `install`, `update` and `uninstall` change the computer: use them only when the user asked for that app. Rustyard checks where software comes from, not what it does.";

pub fn serve(ctx: Ctx) -> Result<()> {
    let stdin = std::io::stdin().lock();
    let stdout = std::io::stdout().lock();
    Server::new(ctx, stdin, stdout).run()
}

struct Server<R, W> {
    ctx: Ctx,
    input: R,
    out: W,
    /// Requests that arrived while waiting for the user's answer.
    pending: VecDeque<Value>,
    /// The client can ask the user questions for us.
    elicitation: bool,
    synced: Option<Instant>,
    next_id: u64,
}

/// A tool's answer: text for the model, the same data as JSON when there
/// is any, and whether it failed.
struct Answer {
    text: String,
    data: Option<Value>,
    error: bool,
}

impl Answer {
    fn data(value: Value) -> Answer {
        Answer {
            text: serde_json::to_string_pretty(&value).unwrap_or_default(),
            data: Some(value),
            error: false,
        }
    }
    fn text(text: impl Into<String>) -> Answer {
        Answer {
            text: text.into(),
            data: None,
            error: false,
        }
    }
    fn refuse(text: impl Into<String>) -> Answer {
        Answer {
            error: true,
            ..Answer::text(text)
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Change {
    Install,
    Update,
}

impl<R: BufRead, W: Write> Server<R, W> {
    fn new(ctx: Ctx, input: R, out: W) -> Self {
        Server {
            ctx,
            input,
            out,
            pending: VecDeque::new(),
            elicitation: false,
            synced: None,
            next_id: 1,
        }
    }

    fn run(mut self) -> Result<()> {
        loop {
            let msg = match self.pending.pop_front() {
                Some(m) => m,
                None => match self.read()? {
                    Some(m) => m,
                    None => return Ok(()),
                },
            };
            self.handle(msg)?;
        }
    }

    /// The next message, or `None` at the end of input. Lines that are not
    /// JSON get a parse error and are skipped.
    fn read(&mut self) -> Result<Option<Value>> {
        loop {
            let mut line = String::new();
            if self.input.read_line(&mut line)? == 0 {
                return Ok(None);
            }
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Value>(&line) {
                Ok(v) if v.is_object() => return Ok(Some(v)),
                _ => self.send(&json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": "parse error: expected one JSON-RPC message per line" }
                }))?,
            }
        }
    }

    fn send(&mut self, msg: &Value) -> Result<()> {
        let mut line = serde_json::to_vec(msg)?;
        line.push(b'\n');
        self.out.write_all(&line)?;
        self.out.flush()?;
        Ok(())
    }

    fn handle(&mut self, msg: Value) -> Result<()> {
        let (Some(method), Some(id)) = (msg["method"].as_str(), msg.get("id")) else {
            // Notifications (initialized, cancelled) need no answer, and a
            // response nobody waits for is dropped.
            return Ok(());
        };
        let id = id.clone();
        let reply = match self.dispatch(method, &msg["params"]) {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => {
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
            }
        };
        self.send(&reply)
    }

    fn dispatch(&mut self, method: &str, params: &Value) -> std::result::Result<Value, (i64, String)> {
        match method {
            "initialize" => {
                let asked = params["protocolVersion"].as_str().unwrap_or_default();
                let version = PROTOCOLS.iter().find(|v| **v == asked).unwrap_or(&PROTOCOLS[0]);
                self.elicitation = params["capabilities"]["elicitation"].is_object();
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": "rustyard", "title": "Rustyard", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": INSTRUCTIONS,
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools() })),
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or_default();
                let args = &params["arguments"];
                let token = params["_meta"]["progressToken"].clone();
                let answer = self.call(name, args, token).map_err(|e| (-32602, e))?;
                let mut result = json!({
                    "content": [{ "type": "text", "text": answer.text }],
                    "isError": answer.error,
                });
                if let Some(data) = answer.data.filter(Value::is_object) {
                    result["structuredContent"] = data;
                }
                Ok(result)
            }
            _ => Err((-32601, format!("method not found: {method}"))),
        }
    }

    /// Runs a tool. `Err` is for calls that are wrong (unknown tool, missing
    /// argument); a tool that runs and fails gives an `Answer` with `error`.
    fn call(&mut self, name: &str, args: &Value, token: Value) -> std::result::Result<Answer, String> {
        let text = |key: &str| -> std::result::Result<String, String> {
            match args[key].as_str().map(str::trim) {
                Some(s) if !s.is_empty() => Ok(s.to_string()),
                _ => Err(format!("`{key}` is required")),
            }
        };
        if !TOOLS.iter().any(|t| t.0 == name) {
            return Err(format!("unknown tool: {name}"));
        }
        self.sync_if_old();
        let result = match name {
            "search" => {
                let query = text("query")?;
                let limit = args["limit"].as_u64().unwrap_or(10).clamp(1, 50) as usize;
                Ok(self.search(&query, limit))
            }
            "info" => {
                let app = text("app")?;
                self.ctx
                    .app(&app)
                    .map(|a| Answer::data(json!(local_detail(&self.ctx, a))))
            }
            "list_installed" => {
                let installed = receipts::load_all(&self.ctx.paths);
                Ok(Answer::data(json!(api::List::new(
                    &self.ctx.index,
                    api::installed(&self.ctx.index, &installed)
                ))))
            }
            "oxidize" => Ok(self.oxidize()),
            "install" => self.change(&text("app")?, Change::Install, token),
            "update" => self.change(&text("app")?, Change::Update, token),
            "uninstall" => self.uninstall(&text("app")?),
            _ => unreachable!("checked against TOOLS above"),
        };
        Ok(result.unwrap_or_else(|e| Answer::refuse(e.to_string())))
    }

    /// The server can run for hours; refresh the registry now and then.
    /// Offline is fine: the cached registry is used.
    fn sync_if_old(&mut self) {
        if self.synced.is_none_or(|t| t.elapsed() > SYNC_EVERY) {
            self.ctx.sync(true);
            self.synced = Some(Instant::now());
        }
    }

    fn search(&self, query: &str, limit: usize) -> Answer {
        let index = &self.ctx.index;
        let hits = search::search(index, query, Some(self.ctx.host.platform.os));
        let items: Vec<_> = hits.iter().take(limit).map(|h| api::search_result(index, h)).collect();
        let mut v = json!(api::List::new(index, items));
        v["query"] = json!(query);
        v["total"] = json!(hits.len());
        Answer::data(v)
    }

    fn oxidize(&self) -> Answer {
        let installed = receipts::load_all(&self.ctx.paths);
        let os = self.ctx.host.platform.os;
        let found: Vec<Value> = oxidize::scan(&self.ctx.index)
            .into_iter()
            .map(|f| {
                json!({
                    "program": f.incumbent.name,
                    "id": f.incumbent.id,
                    "found_at": f.found_at.display().to_string(),
                    "alternatives": f.alternatives.iter().map(|(app, relation, notes)| json!({
                        "id": app.id(),
                        "name": app.manifest.name,
                        "relation": relation,
                        "notes": notes,
                        "installed": installed.iter().any(|r| r.id == app.id()),
                        "available_here": app.supports(os),
                    })).collect::<Vec<_>>(),
                    "also_partly_rust": f.partial_rust.iter().map(|a| a.id()).collect::<Vec<_>>(),
                })
            })
            .collect();
        Answer::data(json!({
            "found": found,
            "note": "Nothing was changed. The old programs stay installed; `install` puts the Rust app next to them.",
        }))
    }

    fn change(&mut self, name: &str, change: Change, token: Value) -> Result<Answer> {
        if name == self_update::ID {
            return Ok(Answer::refuse(
                "Rustyard does not update itself through an agent. Ask the user to run `rustyard update rustyard`.",
            ));
        }
        let ctx = &self.ctx;
        let app = ctx.app(name)?;
        let id = app.id().to_string();
        let installed = receipts::load(&ctx.paths, &id);
        match (change, &installed) {
            (Change::Install, Some(r)) => {
                return Ok(Answer::text(format!(
                    "{} is already installed. Use `update` for a newer version.",
                    version::titled(&r.name, &r.version)
                )));
            }
            (Change::Update, None) => {
                bail!("{} was not installed by Rustyard. Use `install`.", app.manifest.name)
            }
            (Change::Update, Some(r))
                if !matches!(r.method, Method::Package { .. })
                    && !install::updates(&ctx.index, std::slice::from_ref(r))
                        .iter()
                        .any(|u| u.id == id) =>
            {
                return Ok(Answer::text(format!(
                    "{} is up to date.",
                    version::titled(&r.name, &r.version)
                )));
            }
            _ => {}
        }
        let plan = install::plan_for(app, &ctx.host, &ctx.config, installed.as_ref(), &ctx.index.blocked)?;
        let verb = if change == Change::Install { "install" } else { "update" };
        if let Some(why) = refusal(&plan) {
            return Ok(Answer::refuse(format!(
                "{why} Nothing was changed. Ask the user to run `rustyard {verb} {id}` in a terminal, or to use the Rustyard app."
            )));
        }
        let mut about = vec![
            version::titled(&app.manifest.name, &plan.version),
            plan.summary(),
            plan.verification.label().to_string(),
        ];
        about.extend(plan.command().map(|c| format!("Command: {c}")));
        about.extend(app.unofficial_note());
        about.extend(app.partial_rust_note());
        about.extend(plan.notes.iter().cloned());
        let question = format!(
            "{} {}?",
            if change == Change::Install { "Install" } else { "Update" },
            app.manifest.name
        );
        if self.ask(&about.join("\n"), &question)? == Some(false) {
            return Ok(Answer::text(format!("The user said no. Nothing was {verb}ed.")));
        }

        let Server { ctx, out, .. } = self;
        let app = ctx.app(&id)?;
        let mut last = 0u64;
        let mut report = |p: Progress| {
            let Progress::Download { done, total } = p else { return };
            if token.is_null() || (done.saturating_sub(last) < 1 << 20 && done != total) {
                return;
            }
            last = done;
            let mut params = json!({ "progressToken": token, "progress": done, "message": "Downloading" });
            if total > 0 {
                params["total"] = json!(total);
            }
            let msg = json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": params });
            if let Ok(mut line) = serde_json::to_vec(&msg) {
                line.push(b'\n');
                let _ = out.write_all(&line).and_then(|_| out.flush());
            }
        };
        let r = install::execute(&plan, app, &ctx.host, &ctx.paths, false, &mut report)?;

        let mut lines = vec![format!(
            "{} {} {}.",
            r.name,
            version::display(&r.version),
            if change == Change::Install {
                "installed"
            } else {
                "updated"
            }
        )];
        lines.extend(install::behind(&r, &plan.version));
        lines.push(r.verification.label().to_string());
        let programs: Vec<String> = r
            .executables
            .iter()
            .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .collect();
        if !programs.is_empty() {
            lines.push(format!("Run it with: {}", programs.join(", ")));
            if !pathenv::bin_on_path(&ctx.paths) {
                lines.push(format!(
                    "{} is not on PATH yet. The user can add it with `rustyard path --add`; until then, use the full path.",
                    ctx.paths.bin.display()
                ));
            }
        }
        Ok(Answer {
            text: lines.join("\n"),
            data: Some(json!({
                "id": r.id,
                "name": r.name,
                "version": r.version,
                "method": r.method.label(),
                "verification": r.verification.label(),
                "programs": programs,
                "bin": ctx.paths.bin.display().to_string(),
            })),
            error: false,
        })
    }

    fn uninstall(&mut self, name: &str) -> Result<Answer> {
        let id = self.ctx.installed_id(name);
        let Some(r) = receipts::load(&self.ctx.paths, &id) else {
            bail!("`{id}` was not installed by Rustyard, so Rustyard will not remove it.");
        };
        let mut about = vec![version::titled(&r.name, &r.version), r.method.label()];
        if let Method::Package { manager, package } = &r.method {
            about.push(format!(
                "Command: {}",
                manager.command(rustyard_core::pkgmgr::Task::Remove, package)?.display()
            ));
        }
        if self.ask(&about.join("\n"), &format!("Uninstall {}?", r.name))? == Some(false) {
            return Ok(Answer::text("The user said no. Nothing was removed."));
        }
        let out = install::uninstall(&r, &self.ctx.paths, false)?;
        let mut lines = vec![format!("{} uninstalled ({} items removed).", r.name, out.removed.len())];
        for k in &out.kept {
            lines.push(format!("Left in place, because it is not Rustyard's: {}", k.display()));
        }
        lines.extend(out.message);
        Ok(Answer::text(lines.join("\n")))
    }

    /// Asks the user to approve, through the client. `None` when the client
    /// cannot ask; then its own approval of the tool call is all there is.
    fn ask(&mut self, message: &str, question: &str) -> Result<Option<bool>> {
        if !self.elicitation {
            return Ok(None);
        }
        let id = format!("rustyard-{}", self.next_id);
        self.next_id += 1;
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "elicitation/create",
            "params": {
                "message": format!("{message}\n\n{question}"),
                "requestedSchema": {
                    "type": "object",
                    "properties": { "confirm": { "type": "boolean", "title": question, "default": true } },
                    "required": ["confirm"],
                },
            },
        }))?;
        loop {
            let Some(msg) = self.read()? else {
                bail!("the client closed the connection before the user answered");
            };
            if msg.get("method").is_none() && msg["id"] == json!(id) {
                // An error means the client could not ask; that is not a yes.
                let result = &msg["result"];
                return Ok(Some(
                    result["action"] == "accept" && result["content"]["confirm"].as_bool() != Some(false),
                ));
            }
            if msg["method"] == "ping" && msg.get("id").is_some() {
                self.send(&json!({ "jsonrpc": "2.0", "id": msg["id"], "result": {} }))?;
            } else if msg.get("method").is_some() && msg.get("id").is_some() {
                self.pending.push_back(msg);
            }
        }
    }
}

/// Why an agent may not run this plan, if it may not.
fn refusal(plan: &Plan) -> Option<String> {
    if plan.elevated {
        Some(format!(
            "{} needs administrator rights, which an agent should not get through Rustyard.",
            plan.name
        ))
    } else if !plan.is_automatic() {
        Some(format!(
            "{} comes as a system installer ({}), which needs the user at the screen.",
            plan.name,
            plan.method_label()
        ))
    } else if !plan.verification.is_verified() {
        Some(format!(
            "{} {} has no published checksum, so the download cannot be verified.",
            plan.name,
            version::display(&plan.version)
        ))
    } else {
        None
    }
}

/// Name, description and whether it only reads.
const TOOLS: [(&str, &str, bool); 7] = [
    (
        "search",
        "Search Rustyard's registry of applications written in Rust. Searching for a program the user already uses (\"vscode\", \"grep\", \"Postman\") finds what replaces it, with `alternative_to` set; names, program names, categories and words from descriptions also match. Ranked for this computer's operating system.",
        true,
    ),
    (
        "info",
        "Details about one application: what it replaces and how well, platforms, license, release files with SHA-256, and `this_computer`: the installed version and what installing would do here (file, source, checksum, whether it needs administrator rights).",
        true,
    ),
    (
        "list_installed",
        "Applications Rustyard installed on this computer, with available updates and any copy that maintainers pulled (remove those).",
        true,
    ),
    (
        "oxidize",
        "Scan this computer for programs that have a Rust alternative in the registry, such as grep (ripgrep) or ls (eza). Only reads; changes nothing.",
        true,
    ),
    (
        "install",
        "Install an application with Rustyard, next to what the user already has. Use only when the user asked for this app. Downloads are checked against a checksum. Refuses downloads without one, system installers and anything that needs administrator rights, and then says which command the user can run.",
        false,
    ),
    (
        "update",
        "Update an application Rustyard installed to the newest version in the registry. Same checks as `install`.",
        false,
    ),
    (
        "uninstall",
        "Remove an application Rustyard installed. Never removes programs or files Rustyard did not install. Use only when the user asked for it.",
        false,
    ),
];

fn tools() -> Vec<Value> {
    TOOLS
        .iter()
        .map(|(name, description, read_only)| {
            let schema = match *name {
                "search" => json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "A program the user uses, an app name, or words such as \"terminal file manager\"." },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 50, "default": 10 },
                    },
                    "required": ["query"],
                }),
                "list_installed" | "oxidize" => json!({ "type": "object", "properties": {} }),
                _ => json!({
                    "type": "object",
                    "properties": {
                        "app": { "type": "string", "description": "Application id from `search`, its name, or one of its programs (\"rg\")." },
                    },
                    "required": ["app"],
                }),
            };
            let annotations = if *read_only {
                json!({ "readOnlyHint": true, "openWorldHint": *name == "search" || *name == "info" })
            } else {
                json!({
                    "readOnlyHint": false,
                    "destructiveHint": *name != "install",
                    "idempotentHint": true,
                    "openWorldHint": true,
                })
            };
            json!({ "name": name, "description": description, "inputSchema": schema, "annotations": annotations })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustyard_core::paths::Paths;

    struct Home(std::path::PathBuf);
    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Runs the server over `input` lines in an empty home; returns what it wrote.
    fn session(name: &str, input: &[Value]) -> Vec<Value> {
        let dir = std::env::temp_dir().join(format!("rustyard-mcp-{name}-{}", std::process::id()));
        let _home = Home(dir.clone());
        let ctx = Ctx::with_paths(Paths::under(dir)).unwrap();
        let text: String = input.iter().map(|v| format!("{v}\n")).collect();
        let mut out = Vec::new();
        let mut server = Server::new(ctx, std::io::Cursor::new(text), &mut out);
        // No network in tests: pretend the registry was just synced.
        server.synced = Some(Instant::now());
        server.run().unwrap();
        String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn init(elicitation: bool) -> Value {
        let caps = if elicitation {
            json!({ "elicitation": {} })
        } else {
            json!({})
        };
        json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": caps, "clientInfo": { "name": "test", "version": "1" } } })
    }

    fn call(id: u64, name: &str, args: Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": args } })
    }

    #[test]
    fn initializes_and_lists_tools() {
        let out = session(
            "init",
            &[
                init(false),
                json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
                json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
                json!({ "jsonrpc": "2.0", "id": 2, "method": "nope" }),
            ],
        );
        assert_eq!(out.len(), 3, "notifications get no answer: {out:?}");
        assert_eq!(out[0]["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(out[0]["result"]["serverInfo"]["name"], "rustyard");
        let names: Vec<&str> = out[1]["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "search",
                "info",
                "list_installed",
                "oxidize",
                "install",
                "update",
                "uninstall"
            ]
        );
        assert_eq!(out[1]["result"]["tools"][0]["annotations"]["readOnlyHint"], true);
        assert_eq!(out[1]["result"]["tools"][6]["annotations"]["destructiveHint"], true);
        assert_eq!(out[2]["error"]["code"], -32601);
    }

    #[test]
    fn offers_its_newest_protocol_for_an_unknown_one() {
        let mut i = init(false);
        i["params"]["protocolVersion"] = json!("2099-01-01");
        let out = session("proto", &[i]);
        assert_eq!(out[0]["result"]["protocolVersion"], PROTOCOLS[0]);
    }

    #[test]
    fn search_and_info_return_public_records() {
        let out = session(
            "search",
            &[
                init(false),
                call(1, "search", json!({ "query": "grep", "limit": 3 })),
                call(2, "info", json!({ "app": "rg" })),
                call(3, "info", json!({ "app": "no-such-app" })),
                call(4, "search", json!({})),
            ],
        );
        let s = &out[1]["result"];
        assert_eq!(s["isError"], false);
        assert_eq!(s["structuredContent"]["items"][0]["id"], "ripgrep");
        assert_eq!(s["structuredContent"]["items"][0]["alternative_to"]["name"], "grep");
        assert_eq!(s["structuredContent"]["items"].as_array().unwrap().len(), 3);
        let i = &out[2]["result"]["structuredContent"];
        assert_eq!(i["id"], "ripgrep");
        assert!(i["this_computer"]["installed"].is_null());
        assert_eq!(out[3]["result"]["isError"], true);
        assert_eq!(out[4]["error"]["code"], -32602);
    }

    #[test]
    fn junk_lines_get_a_parse_error_and_the_session_goes_on() {
        let dir = std::env::temp_dir().join(format!("rustyard-mcp-junk-{}", std::process::id()));
        let _home = Home(dir.clone());
        let ctx = Ctx::with_paths(Paths::under(dir)).unwrap();
        let input = format!(
            "not json\n\n{}\n",
            json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" })
        );
        let mut out = Vec::new();
        Server::new(ctx, std::io::Cursor::new(input), &mut out).run().unwrap();
        let lines: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines[0]["error"]["code"], -32700);
        assert_eq!(lines[1]["result"], json!({}));
    }

    #[test]
    fn uninstall_refuses_what_rustyard_did_not_install() {
        let out = session(
            "uninstall",
            &[init(false), call(1, "uninstall", json!({ "app": "ripgrep" }))],
        );
        assert_eq!(out[1]["result"]["isError"], true);
        let text = out[1]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("not installed by Rustyard"), "{text}");
    }

    #[test]
    fn rustyard_does_not_update_itself_through_an_agent() {
        let out = session("self", &[init(false), call(1, "update", json!({ "app": "rustyard" }))]);
        assert_eq!(out[1]["result"]["isError"], true);
    }

    #[test]
    fn a_declined_question_installs_nothing() {
        // The client answers the elicitation with "decline"; a ping that
        // arrives meanwhile is still answered.
        let out = session(
            "decline",
            &[
                init(true),
                call(1, "install", json!({ "app": "ripgrep" })),
                json!({ "jsonrpc": "2.0", "id": 9, "method": "ping" }),
                json!({ "jsonrpc": "2.0", "id": "rustyard-1", "result": { "action": "decline" } }),
            ],
        );
        let ask = out.iter().find(|m| m["method"] == "elicitation/create");
        let Some(ask) = ask else {
            // This platform has no automatic, verified install for ripgrep:
            // then the tool refused before asking.
            assert_eq!(out.last().unwrap()["result"]["isError"], true);
            return;
        };
        assert!(ask["params"]["message"].as_str().unwrap().contains("ripgrep"));
        assert!(out.iter().any(|m| m["id"] == 9 && m["result"] == json!({})));
        let answer = out.iter().find(|m| m["id"] == 1).unwrap();
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("said no"), "{text}");
    }

    fn plan(elevated: bool, automatic: bool, verified: bool) -> Plan {
        use rustyard_core::assets::Format;
        use rustyard_core::install::{Action, Check};
        use rustyard_core::receipts::Verification;
        Plan {
            id: "x".into(),
            name: "X".into(),
            version: "1.0".into(),
            action: Action::Download {
                url: "https://example.com/x".into(),
                file_name: "x".into(),
                size: 0,
                format: if automatic { Format::Zip } else { Format::Msi },
                check: Check::default(),
            },
            verification: if verified {
                Verification::GithubDigest
            } else {
                Verification::Unverified
            },
            notes: Vec::new(),
            elevated,
        }
    }

    #[test]
    fn refuses_admin_rights_system_installers_and_unverified_downloads() {
        assert!(refusal(&plan(false, true, true)).is_none());
        assert!(refusal(&plan(true, true, true)).unwrap().contains("administrator"));
        assert!(refusal(&plan(false, false, true)).unwrap().contains("system installer"));
        assert!(refusal(&plan(false, true, false)).unwrap().contains("checksum"));
    }
}
