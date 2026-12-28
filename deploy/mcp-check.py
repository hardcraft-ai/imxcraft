#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""mcp-check.py [board] – runs through every tool of the board's MCP server and the things that must be refused."""
import base64, json, subprocess, sys
p = subprocess.Popen(["ssh", "-T", "-o", "BatchMode=yes", f"imxagent@{(sys.argv[1:] or ['192.168.77.1'])[0]}"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
n = 0
def rpc(method, params=None, note=False):
    global n; n += 1
    m = {"jsonrpc": "2.0", "method": method, "params": params or {}}
    if not note: m["id"] = n
    p.stdin.write(json.dumps(m) + "\n"); p.stdin.flush()
    while not note:
        r = json.loads(p.stdout.readline())
        if r.get("id") == n: return r
def call(tool, **a):
    r = rpc("tools/call", {"name": tool, "arguments": a}); r = r.get("result", {"isError": True, "content": [{"type": "text", "text": str(r.get("error"))}]})
    return bool(r.get("isError")), r["content"][0]
bad = 0
def check(what, ok, got=""):
    global bad; bad += not ok; print("ok  " if ok else "FAIL", what, str(got)[:230])
i = rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "mcp-check", "version": "1"}})["result"]
check("handshake", "instructions" in i, i["protocolVersion"]); rpc("notifications/initialized", note=True)
tools = [t["name"] for t in rpc("tools/list")["result"]["tools"]]
check("no tool can touch an alarm", not [t for t in tools if any(w in t for w in ("silence", "pause", "acknowledge", "limit"))], tools)
values = json.loads(call("get_values")[1]["text"])["values"]; first = values[0]["name"] if values else ""  # none without a sensor
for t, a in [("get_values", {}), ("list_alerts", {}), ("explain_alarm_rule", {"id": 2}), *([("get_trend", {"name": first, "seconds": 60})] if first else []), ("get_device_status", {}), ("list_scenarios", {}), ("show_text", {"model": "mcp-check", "text": "Yhteys toimii. Testiteksti poistuu itsestään."}), ("highlight_control", {"control": "pause_audio"}), ("get_proposal", {})]:
    e, c = call(t, **a); check(t, not e, c.get("text"))
e, c = call("take_screenshot"); check("take_screenshot", not e and c["type"] == "image", c.get("mimeType", c))
if not e: open("/tmp/mcp-check.png", "wb").write(base64.b64decode(c["data"]))
for what, t, a in [("too long text", "show_text", {"model": "x", "text": "x" * 131}), ("unknown control", "highlight_control", {"control": "limits"}), ("unknown scenario", "start_scenario", {"id": "x"}), ("invented tool", "acknowledge_alarm", {"id": 1})]:
    e, c = call(t, **a); check("refused: " + what, e, c.get("text"))
call("clear_text"); p.stdin.close(); print("FAILED" if bad else "all passed"); sys.exit(bad)
