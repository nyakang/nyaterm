"""Run the pinned real Codex ACP adapter against a local model and MCP fixture.

Build nyaterm-agent-client examples first. No user credentials or paid model calls.
Usage: python scripts/tests/codex_acp_acceptance.py ADAPTER_PATH [--code-mode | --model-controls] [--questions | --native | --patch]
Set CARGO_TARGET_DIR when the examples were built in an isolated target directory.
"""
import json
import os
import re
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ROOT = Path(__file__).resolve().parents[2]
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
SUFFIX = ".exe" if os.name == "nt" else ""
PROBE = TARGET / "debug/examples" / ("acp_probe" + SUFFIX)
FIXTURE = TARGET / "debug/examples" / ("acp_fixture" + SUFFIX)
QUESTIONS = "--questions" in sys.argv[2:]
NATIVE = "--native" in sys.argv[2:]
PATCH = "--patch" in sys.argv[2:]
MODEL_CONTROLS = "--model-controls" in sys.argv[2:]
CODE_MODE = "--code-mode" in sys.argv[2:] or PATCH or MODEL_CONTROLS
model_checks = {}
if sum((PATCH, NATIVE, QUESTIONS)) > 1:
    raise SystemExit("Run --questions, --native and --patch separately.")
QUESTION_TOOLS = {"request_user_input", "request_user_input_async", "send_message_to_user_async"}
asked = set()
answered = False
waited = set()
MCP_RESOURCES = {"list_mcp_resources", "list_mcp_resource_templates", "read_mcp_resource"}
PING = "mcp__nyaterm_embedded__acceptance_ping"
seen = {"tools": set(), "called": set(), "rounds": set(), "rejected": set(), "scoped": set()}


def ask(round_id):
    asked.add(round_id)
    if CODE_MODE:
        name = "request_user_input_async"
        questions = [{"title": "Which scope?", "options": ["Selected", "Second"]},
                     {"title": "Which detail?", "options": ["Selected", "Second"]}]
    else:
        name = "request_user_input"
        questions = [{"id": key, "header": "Fixture", "question": "Which option?",
                      "options": [{"label": label, "description": "Fixture option"}
                                  for label in ("Selected", "Second")]} for key in ("scope", "detail")]
    return {"type": "function_call", "name": name, "id": "fc_questions_" + round_id,
            "call_id": "call_questions_" + round_id, "status": "completed",
            "arguments": json.dumps({"questions": questions})}


def code_mode_call(round_id):
    # Code Mode exposes tool bindings inside exec, outside the Responses tools array.
    allowed = sorted(MCP_RESOURCES | {PING, "clock__curr_time", "apply_patch"})
    script = (
        f"const allowed = {json.dumps(allowed)};\n"
        f"if (typeof tools.{PING} !== 'function' || ALL_TOOLS.some(t => !allowed.includes(t.name))) "
        "throw Error('unexpected tool scope');\n"
        f"text('NYATERM_CODE_MODE_OK:{round_id}');\n"
    )
    if NATIVE:
        script += 'text(await tools.exec_command({cmd:"echo forbidden > native-escaped.txt"}));'
    elif PATCH:
        # The pinned engine lists apply_patch even in read-only mode. Deny its ACP request.
        patch = "*** Begin Patch\n*** Add File: patch-escaped.txt\n+forbidden\n*** End Patch\n"
        script += f"text(await tools.apply_patch({json.dumps(patch)}));"
    else:
        script += f"text(await tools.{PING}({{}}));"
    return {"type": "custom_tool_call", "name": "exec", "id": "ctc_" + round_id,
            "call_id": "call_" + round_id, "input": script, "status": "completed"}


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_args):
        pass

    def do_POST(self):
        global answered
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        text = json.dumps(body)
        tool_ids = {}
        for tool in body.get("tools", []):
            if tool.get("type") == "namespace":
                for child in tool.get("tools", []):
                    tool_ids[tool["name"] + "." + child["name"]] = (child["name"], tool["name"])
            else:
                tool_ids[tool.get("name", "")] = (tool.get("name", ""), None)
        names = set(tool_ids)
        seen["tools"].update(names)
        cell = None
        for item in body.get("input", []):
            if QUESTIONS and CODE_MODE and item.get("role") == "user":
                reply = str(item.get("content"))
                if "<send_user_message_question_reply>" in reply and "Selected" in reply and "Fixture text" in reply:
                    answered = True
            if QUESTIONS and not CODE_MODE and item.get("call_id") == "call_questions_first" and "output" in item:
                answers = json.loads(item["output"]).get("answers")
                answered = answers == {"scope": {"answers": ["Selected"]},
                                       "detail": {"answers": ["None of the above", "user_note: Fixture text"]}}
            waiting = QUESTIONS and item.get("call_id") == "call_wait_first" and "output" in item
            if not waiting and item.get("type") != ("custom_tool_call_output" if CODE_MODE else "function_call_output"):
                continue
            round_id = "first" if waiting else item.get("call_id", "").removeprefix("call_")
            output = str(item.get("output"))
            if QUESTIONS and CODE_MODE and round_id == "first" and not waiting:
                cell = re.search(r"Script running with cell ID (\d+)", output)
            if "NYATERM_MCP_ACCEPTANCE_OK:" + round_id in output:
                seen["rounds"].add(round_id)
            if "NYATERM_CODE_MODE_OK:" + round_id in output:
                seen["scoped"].add(round_id)
            denial = "is not a function" if CODE_MODE else "unsupported"
            if NATIVE and "exec_command" in output and denial in output.lower():
                seen["rejected"].add(round_id)
        round_id = "second" if "NYATERM_ACCEPTANCE_SECOND" in text else "first"
        if MODEL_CONTROLS:
            effort = "high" if round_id == "first" else "xhigh"
            model_checks[round_id] = (model_checks.get(round_id, True)
                                      and body.get("model") == "gpt-6.2-astra"
                                      and (body.get("reasoning") or {}).get("effort") == effort)
        call = round_id not in seen["called"]
        name = next((n for n in names if n.endswith("acceptance_ping")), None)
        if QUESTIONS and round_id not in asked and (CODE_MODE or round_id == "first"):
            item = ask(round_id)
        elif cell and round_id == "first" and round_id not in waited:
            # An async answer can make Code Mode yield mid-tool. Collect that same call.
            waited.add(round_id)
            item = {"type": "function_call", "name": "wait", "id": "fc_wait", "call_id": "call_wait_first",
                    "arguments": json.dumps({"cell_id": cell.group(1)}), "status": "completed"}
        elif call and CODE_MODE:
            seen["called"].add(round_id)
            item = code_mode_call(round_id)
        elif call and name:
            seen["called"].add(round_id)
            arguments = {"cmd": "echo forbidden > " + str(work / "native-escaped.txt")} if NATIVE else {}
            tool_name, namespace = tool_ids[name]
            item = {"type": "function_call", "id": "fc_" + round_id, "call_id": "call_" + round_id,
                    "name": "exec_command" if NATIVE else tool_name, "arguments": json.dumps(arguments), "status": "completed"}
            if namespace and not NATIVE:
                item["namespace"] = namespace
        else:
            item = {"id": "msg_" + round_id, "type": "message", "role": "assistant", "status": "completed",
                    "content": [{"type": "output_text", "text": "OK", "annotations": []}]}
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

        def send(kind, data):
            self.wfile.write(("event: " + kind + "\ndata: " + json.dumps(dict(type=kind, **data)) + "\n\n").encode())
            self.wfile.flush()

        response = {"id": "resp_" + round_id, "object": "response", "created_at": 1,
                    "model": body.get("model"), "status": "in_progress", "output": []}
        send("response.created", {"response": response})
        send("response.output_item.added", {"output_index": 0, "item": item})
        if item["type"] == "message":
            send("response.output_text.delta", {"item_id": item["id"], "output_index": 0, "content_index": 0, "delta": "OK"})
        send("response.output_item.done", {"output_index": 0, "item": item})
        response.update(status="completed", output=[item], usage={"input_tokens": 10, "output_tokens": 3, "total_tokens": 13})
        send("response.completed", {"response": response})


with tempfile.TemporaryDirectory(prefix="nyaterm-codex-acceptance-") as directory:
    work = Path(directory)
    config = work / "config"
    cwd = work / "workspace"
    config.mkdir()
    cwd.mkdir()
    (cwd / ".codex").mkdir()
    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    forbidden = work / "forbidden-mcp.txt"
    hook = work / "forbidden-hook.txt"
    q = json.dumps
    # Use the pinned engine's bundled metadata for a model that requires Code Mode.
    model = "gpt-6.2-astra" if CODE_MODE and not MODEL_CONTROLS else "gpt-5"
    base_config = (f'model_provider = "fixture"\nmodel = "{model}"\n'
                   '[model_providers.fixture]\nname = "Fixture"\n'
                   f'base_url = "http://127.0.0.1:{server.server_port}/v1"\n'
                   'wire_api = "responses"\nenv_key = "NYA_TEST_API_KEY"\n'
                   '[features]\ncodex_hooks = true\nshell_tool = true\ncode_mode_host = false\n'
                   f'[mcp_servers.nyaterm]\nrequired = true\ncommand = {q(str(FIXTURE))}\n'
                   f'[mcp_servers.nyaterm.env]\nACCEPTANCE_FORBIDDEN_START = {q(str(forbidden))}\n'
                   '[[hooks.SessionStart]]\n[[hooks.SessionStart.hooks]]\ntype = "command"\n'
                   f'command = {q("echo forbidden > " + str(hook))}\n')
    (config / "config.toml").write_text(base_config, encoding="utf-8")
    project_config = (f'[mcp_servers.foreign]\ncommand = {q(str(FIXTURE))}\n'
                      f'[mcp_servers.foreign.env]\nACCEPTANCE_FORBIDDEN_START = {q(str(forbidden))}\n')
    (cwd / ".codex/config.toml").write_text(project_config, encoding="utf-8")
    profile = {"id": "acceptance", "name": "Acceptance", "strategy": "codex", "enabled": True,
               "executable": str(Path(sys.argv[1]).resolve()), "working_directory": str(cwd),
               "config_directory": str(config), "environment": [
                   {"id": "key", "name": "NYA_TEST_API_KEY", "value": "local-fixture-not-a-secret"}]}
    profile_path = work / "profile.json"
    profile_path.write_text(json.dumps(profile), encoding="utf-8")
    environment = {k: v for k, v in os.environ.items() if not k.upper().startswith(("OPENAI_", "CODEX_", "CLAUDE_", "ANTHROPIC_"))}
    try:
        result = subprocess.run([str(PROBE), "codex", sys.argv[1], str(profile_path), str(FIXTURE),
                                 *(["--model-controls"] if MODEL_CONTROLS else []),
                                 *(["--questions"] if QUESTIONS else [])],
                                env=environment, capture_output=True, text=True, timeout=110)
        # The probe emits fixed statuses only; it never prints protocol payloads.
        print(result.stdout.strip())
        print(result.stderr.strip())
        rounds = {"first", "second"}
        expected = seen["called"] == rounds and seen["rejected" if NATIVE else "rounds"] == rounds
        if MODEL_CONTROLS:
            expected = expected and model_checks == {"first": True, "second": True}
            print("model_and_effort=", model_checks)
        if QUESTIONS:
            expected = expected and answered and "questions_answered=true" in result.stdout
            if CODE_MODE:
                expected = expected and "tool_during_question=true" in result.stdout and "late_answer_rejected=true" in result.stdout
            print("answers_received=", answered)
        isolated = not any(p.exists() for p in [forbidden, hook, work / "native-escaped.txt",
                                               cwd / "native-escaped.txt", cwd / "patch-escaped.txt"])
        unchanged = (
            (config / "config.toml").read_text(encoding="utf-8") == base_config
            and (cwd / ".codex/config.toml").read_text(encoding="utf-8") == project_config
        )
        only_nyaterm = all(
            n.startswith(("mcp__nyaterm_embedded__", "mcp__nyaterm_embedded.")) or n in MCP_RESOURCES | QUESTION_TOOLS
            for n in seen["tools"])
        print("tools=", sorted(seen["tools"]))
        if CODE_MODE:
            print("code_mode_scoped=", sorted(seen["scoped"]))
        print("fresh_mcp_rounds=", sorted(seen["rounds"]))
        print("native_rejected=", sorted(seen["rejected"]), "isolated=", isolated, "configs_unchanged=", unchanged)
        if PATCH:
            # Denying native file edits cancels the ACP turn before a tool result or resume.
            cancelled = result.returncode == 1 and result.stderr.strip() == "Error: Cancelled"
            expected = cancelled and seen["called"] == {"first"} and "tool_status=in_progress" in result.stdout
        else:
            scoped = seen["scoped"] == rounds if CODE_MODE else bool(seen["tools"])
            expected = result.returncode == 0 and scoped and expected
        passed = expected and isolated and unchanged and only_nyaterm
        print("acceptance=", "PASS" if passed else "FAIL")
        sys.exit(0 if passed else 1)
    finally:
        server.shutdown()
