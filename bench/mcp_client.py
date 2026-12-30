"""Small synchronous MCP stdio client. No access to captures or the graph."""

import json
import os
import select
import time

from trace import require, unique

TOOLS = {
    "start_capture": {"duration_s", "max_bytes"},
    "finish_capture": {"capture_id"},
    "read_capture": {"capture_id", "opening", "from", "to"},
    "discard_capture": {"capture_id"},
}


class Client:
    def __init__(self, process, log):
        self.process = process
        self.log = log
        self.sequence = 0
        self.pending = b""

    def send(self, **message):
        line = json.dumps({"jsonrpc": "2.0", **message}).encode() + b"\n"
        self.process.stdin.write(line)
        self.process.stdin.flush()

    def request(self, method, params, *, after_send=None):
        self.sequence += 1
        self.log("request", self.sequence, method, json.dumps(params))
        self.send(id=self.sequence, method=method, params=params)
        if after_send:
            after_send()
        deadline = time.monotonic() + 10
        while b"\n" not in self.pending:
            wait = deadline - time.monotonic()
            pipe = self.process.stdout
            require(wait > 0 and select.select([pipe], [], [], wait)[0], "MCP reply timed out")
            block = os.read(pipe.fileno(), 65536)
            require(block and len(self.pending) + len(block) <= 1048576, "missing or oversized reply")
            self.pending += block
        line, self.pending = self.pending.split(b"\n", 1)
        reply = json.loads(line.decode(), object_pairs_hook=unique)
        require(reply["jsonrpc"] == "2.0" and type(reply["id"]) is int
                and reply["id"] == self.sequence and "error" not in reply,
                f"unexpected MCP reply to {method}: {reply}")
        return reply["result"]

    def discover(self):
        info = self.request("initialize", {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": {"name": "volume-scout-bench", "version": "1"},
        })
        require(info["protocolVersion"] == "2025-11-25" and "tools" in info["capabilities"],
                "unsupported MCP negotiation")
        self.send(method="notifications/initialized")
        tools = self.request("tools/list", {})["tools"]
        require(len(tools) == len(TOOLS) and {t["name"] for t in tools} == TOOLS.keys(),
                "unexpected MCP tool inventory")
        for tool in tools:
            schema = tool["inputSchema"]
            required = "duration_s" if tool["name"] == "start_capture" else "capture_id"
            require(set(schema["properties"]) == TOOLS[tool["name"]]
                    and schema["required"] == [required] and schema["additionalProperties"] is False,
                    "unexpected tool inputs")
        self.log("discovered", info["protocolVersion"], sorted(TOOLS))

    def call(self, name, arguments, *, error=None, after_send=None):
        reply = self.request("tools/call", {"name": name, "arguments": arguments},
                             after_send=after_send)
        data = reply["structuredContent"]
        self.log("reply", self.sequence, name, json.dumps(data))
        # Some hosts present the SDK's text copy instead of structuredContent.
        for block in reply["content"]:
            require(block["type"] == "text" and json.loads(block["text"], object_pairs_hook=unique) == data,
                    "different disclosure in MCP content")
        require(reply.get("isError", False) is (error is not None)
                and (error is None or data == {"code": error}), f"unexpected {name} result: {data}")
        return data

    def close(self):
        self.process.stdin.close()
        require(self.process.wait(timeout=5) == 0 and not self.pending
                and not self.process.stdout.read(1), "MCP server failed or polluted stdout")
