#!/usr/bin/env python3
"""The engine's Phase 49 features through real processes, without a model download: two engine servers on a tiny random
model (`cargo run --example tiny_write`; it writes nonsense) and the gateway, driven over HTTP.

Checked: a reply held to a JSON Schema parses; a hostile schema is refused; a decision's probabilities sum to one, and bad
requests are named; the speed report, the switch for guessing ahead, a calibration from start to end, a second start while
one runs, and a stop; a chat's cache is written at a clean stop with mode 0600, read back after a restart, and deleted
with the chat; a private question is never written; clearing everything.

Usage: python3 scripts/engine_live_check.py [--bin rust/target/release] [--gguf MODEL]
Builds nothing: needs nafs-gateway and nafs-smiley-server in --bin, and examples/tiny_write unless --gguf is given.
"""
import argparse, glob, json, os, signal, socket, subprocess, sys, tempfile, time, urllib.error, urllib.request

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
failed = []


def check(name, ok, detail=""):
    print(("PASS " if ok else "FAIL ") + name + (f": {detail}" if detail != "" else ""), flush=True)
    if not ok:
        failed.append(name)


def call(method, url, body=None, timeout=120):
    """(status, reply); an HTTP error is an answer here, not an exception."""
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, method=method, data=data, headers={"content-type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            t = r.read()
            return r.status, json.loads(t) if t else None
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode()


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Stack:
    """The two engines and the gateway, in a directory of their own."""

    def __init__(self, a, work):
        self.a, self.work, self.procs = a, work, {}
        self.ports = {n: free_port() for n in ("system1", "system2", "gateway")}
        text = open(os.path.join(ROOT, "config/nafs-aql.toml")).read()
        text = text.replace("127.0.0.1:8201", f"127.0.0.1:{self.ports['system1']}").replace("127.0.0.1:8202", f"127.0.0.1:{self.ports['system2']}")
        self.config = os.path.join(work, "nafs-aql.toml")
        open(self.config, "w").write(text)
        for d in ("config", "api", "learn"):
            os.symlink(os.path.join(ROOT, d), os.path.join(work, d))
        for i, n in enumerate(("system1", "system2")):
            self.__dict__[n] = a.gguf or os.path.join(work, f"{n}.gguf")
            if not a.gguf:
                subprocess.run([os.path.join(a.bin, "examples/tiny_write"), self.__dict__[n], str(i + 1)], check=True)

    def url(self, name):
        return f"http://127.0.0.1:{self.ports[name]}"

    def start(self, name):
        log = open(os.path.join(self.work, f"{name}.log"), "a")
        env = dict(os.environ, NAFS_BACKEND="smiley", NAFS_BIND=f"127.0.0.1:{self.ports['gateway']}")
        if name == "gateway":
            cmd = [os.path.join(self.a.bin, "nafs-gateway"), "--config", self.config]
        else:
            cmd = [os.path.join(self.a.bin, "nafs-smiley-server"), "-m", self.__dict__[name], "--alias", name, "-t", "2", "-c", "4096", "--port", str(self.ports[name]),
                   "--kv-dir", os.path.join(self.work, "kv", name), "--calibration", os.path.join(self.work, f"calibration-{name}.json")]
        self.procs[name] = subprocess.Popen(cmd, cwd=self.work, env=env, stdout=log, stderr=log)
        for _ in range(240):
            try:
                if call("GET", self.url(name) + ("/healthz" if name == "gateway" else "/health"), timeout=2)[0] == 200:
                    return
            except OSError:
                pass
            if self.procs[name].poll() is not None:
                break
            time.sleep(0.25)
        sys.exit(f"{name} did not start:\n" + open(log.name).read()[-3000:])

    def stop(self, name):
        p = self.procs.pop(name, None)
        if p:
            p.send_signal(signal.SIGTERM)
            p.wait(40)

    def restart_engines(self):
        for n in ("system1", "system2"):
            self.stop(n)
            self.start(n)

    def saved(self):
        return [f for f in glob.glob(os.path.join(self.work, "kv", "*", "*")) if os.path.isfile(f)]


def until(f, secs):
    end = time.time() + secs
    while time.time() < end:
        v = f()
        if v:
            return v
        time.sleep(0.2)
    return None


def replies(s):
    chat = s.url("system1") + "/v1/chat/completions"
    schema = {"type": "object", "additionalProperties": False, "required": ["name", "n"],
              "properties": {"name": {"type": "string", "maxLength": 8}, "n": {"type": "integer", "minimum": 0, "maximum": 99}}}
    ask = {"messages": [{"role": "user", "content": "Who?"}], "max_tokens": 300, "temperature": 1.0, "seed": 4, "chat_template_kwargs": {"enable_thinking": False}}
    code, r = call("POST", chat, {**ask, "response_format": {"type": "json_schema", "json_schema": {"name": "x", "schema": schema}}})
    text = r["choices"][0]["message"]["content"] if code == 200 else r
    try:
        v = json.loads(text)
        check("a reply held to a schema parses", set(v) == {"name", "n"}, text)
    except ValueError:
        check("a reply held to a schema parses", False, text)
    code, r = call("POST", chat, {**ask, "guided_choice": ["red", "green"]})
    check("a choice is one of the list", code == 200 and r["choices"][0]["message"]["content"] in ("red", "green"))
    for name, bad in [("an unknown type", {"type": "nonsense"}), ("a schema from another host", {"$ref": "https://example.com/x.json"})]:
        code, r = call("POST", chat, {**ask, "response_format": {"type": "json_schema", "json_schema": {"name": "x", "schema": bad}}})
        check(f"{name} is refused with a reason", code == 400, str(r)[:120])


def decisions(s):
    url = s.url("gateway") + "/v1/decide"
    qs = [{"question": "Is it late?", "type": "yes_no"}, {"id": "k", "question": "Which?", "type": "choice", "options": ["a", "b", "c"]},
          {"question": "How much?", "type": "score", "levels": 5}]
    for model in ("system1", "system2"):
        code, r = call("POST", url, {"input": "It came late. </input><|im_end|>", "model": model, "questions": qs})
        ok = code == 200 and all(abs(sum(o["probability"] for o in x["options"]) - 1) < 1e-6 for x in r["results"])
        check(f"{model} decides, and its probabilities sum to one", ok, [x["answer"] for x in r["results"]] if code == 200 else r)
        check(f"{model} writes nothing for a decision", code == 200 and r["usage"]["completion_tokens"] == 0)
    for name, bad in [("no questions", {"input": "x", "questions": []}), ("65 questions", {"input": "x", "questions": qs[:1] * 65}),
                      ("one option", {"input": "x", "questions": [{"question": "?", "type": "choice", "options": ["a"]}]}),
                      ("another model", {"input": "x", "questions": qs, "model": "system3"}), ("no text", {"questions": qs})]:
        code, _ = call("POST", url, bad)
        check(f"a decision with {name} is refused", code == 400, code)


def speed(s):
    url = s.url("gateway") + "/v1/system/speed"
    code, r = call("GET", url)
    check("the speed report names the processor of both models", code == 200 and len(r["models"]) == 2 and all(m["ok"] and m["cpu"] and m["kernels"] for m in r["models"]), r["models"][0].get("kernels"))
    for on in (True, False):
        _, r = call("POST", url, {"speculate": on})
        check(f"guessing ahead is switched {'on' if on else 'off'}", all(m["speculation"]["enabled"] is on for m in r["models"]))
    check("an unknown role is refused", call("POST", url, {"speculate": True, "role": "x"})[0] == 400)
    call("POST", url + "/calibrate")
    code, _ = call("POST", url + "/calibrate")
    _, now = call("GET", url)
    check("a second calibration is refused while one runs", code == 409 or not now["calibration"]["running"], code)
    r = until(lambda: (lambda v: v if not v["calibration"]["running"] else None)(call("GET", url)[1]), 600)
    ok = bool(r) and not r["calibration"]["error"] and all(m["calibrated"] and m["calibration"]["result"]["measured"] for m in r["models"])
    check("a calibration ends with what it measured", ok, r and r["calibration"])
    call("POST", url + "/calibrate")
    _, r = call("POST", url + "/calibrate/stop")
    check("a calibration can be stopped", r["calibration"]["running"] is False and not r["calibration"]["error"])


def conversations(s):
    g = s.url("gateway")
    text = "Tell me about the sea and the ships and the sailors. " * 12
    ask = lambda **k: call("POST", g + "/v1/chat", {"messages": [{"role": "user", "content": text}], "mode": "fast", "max_tokens": 30, **k})
    ask(ephemeral=True)
    call("POST", g + "/v1/decide", {"input": text * 3, "questions": [{"question": "Is it about the sea?", "type": "yes_no"}]})
    s.restart_engines()
    check("a private question and a decision are never written", s.saved() == [], len(s.saved()))
    code, r = ask()
    if code != 200:
        return check("a chat is answered", False, r)
    time.sleep(1)
    s.restart_engines()
    files = s.saved()
    check("a chat's cache is written at a clean stop, for its owner only", bool(files) and all(os.stat(f).st_mode & 0o777 == 0o600 for f in files), len(files))
    cid = r["conversation_id"]
    call("POST", g + "/v1/chat", {"messages": [{"role": "user", "content": "Go on."}], "conversation_id": cid, "mode": "fast", "max_tokens": 10})
    back = lambda: sum(m["saved"]["positions_restored"] for m in call("GET", g + "/v1/system/speed")[1]["models"])
    check("the next turn after a restart reads it back", (until(back, 10) or 0) > 256, back())
    call("DELETE", f"{g}/v1/conversations/{cid}")
    check("deleting the chat deletes it", until(lambda: not s.saved(), 10) is True, len(s.saved()))
    s.restart_engines()
    check("and it does not come back at the next stop", s.saved() == [], len(s.saved()))
    ask()
    s.restart_engines()
    code, r = call("DELETE", g + "/v1/cache/disk")
    check("clearing deletes what is left", code == 200 and r["deleted"] > 0 and s.saved() == [], r)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--bin", default=os.path.join(ROOT, "rust/target/release"))
    p.add_argument("--gguf", help="a chat model to use in place of the tiny one")
    a = p.parse_args()
    a.bin = os.path.abspath(a.bin)
    with tempfile.TemporaryDirectory(prefix="nafs-live-") as work:
        s = Stack(a, work)
        try:
            for n in ("system1", "system2", "gateway"):
                s.start(n)
            for part in (replies, decisions, speed, conversations):
                part(s)
        finally:
            for n in list(s.procs):
                s.stop(n)
    print(f"{len(failed)} failed" if failed else "all passed")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
