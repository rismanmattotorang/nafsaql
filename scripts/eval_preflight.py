"""Check known-correct code answers against the verifier before an evaluation run: every one must pass.

Usage: python3 scripts/eval_preflight.py REPO_ROOT N_PER_SET   (gateway on :8080; exits 1 if any fails)
A machine without NumPy rejects every EvalPlus answer, which looks like a model that cannot write code."""
import json,sys,urllib.request,collections
ROOT,n=sys.argv[1],int(sys.argv[2]); res=collections.Counter(); bad=[]
for s in ("humaneval_plus","mbpp_plus"):
    T={}
    for l in open(f"{ROOT}/data/bench/{s}.jsonl"): t=json.loads(l); T[t["id"]]=t
    S=[json.loads(l) for l in open(f"{ROOT}/data/bench/_solutions/{s}.jsonl")]
    step=max(1,len(S)//n)
    for x in S[::step]:
        t=T[x["id"]]; code=x.get("solution") or x.get("code") or x.get("canonical_solution") or x.get("answer")
        b={"answer":f"```python\n{code}\n```","verification":t["verification"],"domain":"code"}
        r=json.load(urllib.request.urlopen(urllib.request.Request("http://localhost:8080/v1/verify",json.dumps(b).encode(),{"Content-Type":"application/json"}),timeout=120))
        res[(s,r.get("passed"))]+=1
        if not r.get("passed"): bad.append((x["id"],str(r.get("evidence"))[-250:]))
print(dict(res)); [print("BAD",*b) for b in bad[:6]]
sys.exit(1 if bad else 0)
