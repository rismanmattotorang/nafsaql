#!/usr/bin/env python3
"""Build the question sets of gate G0 and of the thinking-budget curve (docs/release/gate_run_plan.md, decision 037).

  g0_set     3,300 questions: 1,000 maths (baseline_set), 700 structured data (made here), 800 science and 800 general
             knowledge (MMLU-Pro, MIT). The code answers of G0 come from core_set.
  curve_set  750 questions, 150 in each of five areas, to choose a thinking budget (P0-T05). None is in g0_set or core_set.

Structured, science and general questions carry "hidden": the product does not see their check, because a retry could find an
option by elimination, and the message of a failed check would name the expected value.

Usage: python3 -I scripts/build_g0_sets.py [--fetch]
  --fetch  read MMLU-Pro and MBPP again and write data/bench/mmlu_pro_part.jsonl and mbpp_full_part.jsonl (committed; the two
           sets are built from them). It runs MBPP's own solutions, each in a process of its own: a question whose solution
           fails its tests is left out.
"""
import datetime, json, os, random, re, subprocess, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import build_item_set as bi  # noqa: E402

SCIENCE = ["biology", "chemistry", "engineering", "physics"]
GENERAL = ["business", "economics", "health", "history", "law", "other", "philosophy", "psychology"]
NAMES = ["Amina", "Bima", "Clara", "Dewi", "Emil", "Farah", "Goran", "Hana", "Ivan", "Jaya", "Kofi", "Lina", "Mateo", "Nadia", "Omar", "Putri"]
CITIES = ["Bandung", "Cairo", "Denpasar", "Geneva", "Hanoi", "Jakarta", "Kyoto", "Lisbon", "Medan", "Nairobi", "Oslo", "Surabaya"]
GOODS = ["apples", "bolts", "candles", "drums", "envelopes", "flasks", "gloves", "hinges", "lamps", "mugs", "nails", "ropes"]


def fetch():
    """875 science and 875 general questions, the same number from each subject as far as the counts allow."""
    by = {}
    for r in bi.bd.rows("TIGER-Lab/MMLU-Pro", "default", "test", 12032):
        o = r["options"]
        if 4 <= len(o) <= 10 and len(r["question"]) + sum(map(len, o)) <= 3000 and len({x.strip() for x in o}) == len(o):
            by.setdefault(r["category"], []).append(r)
    items, rng = [], random.Random(2031)
    for area, subjects in (("science", SCIENCE), ("general", GENERAL)):
        pool = []
        for s in subjects:
            pool.append(rng.sample(sorted(by[s], key=lambda r: r["question_id"]), 1000 // len(subjects)))
        mixed, seen = [], set()
        for row in zip(*pool):                      # one of each subject in turn
            for r in row:
                if r["question"].strip() not in seen:
                    seen.add(r["question"].strip())
                    mixed.append(r)
        for r in mixed[:950]:
            options = "\n".join(f"{i}. {o.strip()}" for i, o in enumerate(r["options"], 1))
            items.append({"id": f"mmlu-pro-{r['question_id']}", "domain": area, "hidden": True,
                          "prompt": f"{r['question'].strip()}\n\nOptions:\n{options}\n\nChoose the one right option. "
                                    "End your reply with a line of this form: Answer: <number of the option>",
                          "verification": {"reference_answer": str(r["answer_index"] + 1)},
                          "source": f"TIGER-Lab/MMLU-Pro test, {r['category']}", "license": "MIT"})
    bi.bd.write("mmlu_pro_part", items)

    # MBPP beyond its reviewed part. Most of MBPP's training split is also in MBPP+, so mbpp_train cannot serve here.
    number = lambda t: re.sub(r"\D", "", t["id"])
    taken = {number(t) for name in ("mbpp", "mbpp_plus", "mbpp_train", "regression_500") for t in bi.load(name) if t["id"].startswith("mbpp")}
    pool = [r for split, n in (("train", 374), ("validation", 90), ("test", 500)) for r in bi.bd.rows("google-research-datasets/mbpp", "full", split, n)
            if str(r["task_id"]) not in taken]
    rng.shuffle(pool)
    items = []
    for r in pool:
        tests = ([r["test_setup_code"]] if r.get("test_setup_code") else []) + r["test_list"]
        fn = re.match(r"assert\s+\(*(?:\w+\(\s*)??([A-Za-z_]\w*)\(", r["test_list"][0])
        if len(items) == 150:
            break
        if not fn or f"def {fn.group(1)}(" not in r["code"]:
            continue
        try:
            ok = subprocess.run([sys.executable, "-I", "-c", r["code"] + "\n" + "\n".join(tests)], capture_output=True, timeout=10, env={}).returncode == 0
        except subprocess.TimeoutExpired:
            ok = False
        if ok:
            items.append({"id": f"mbpp-full-{r['task_id']}", "domain": "code",
                          "prompt": f"{r['text']}\nWrite a Python function named `{fn.group(1)}`. Your code should pass tests like:\n{r['test_list'][0]}",
                          "verification": {"tests": tests}, "source": "google-research-datasets/mbpp full", "license": "CC-BY-4.0"})
    bi.bd.write("mbpp_full_part", items)


def structured(n, seed):
    """Seeded questions with one right JSON value each; the schema accepts nothing else."""
    rng, out, seen = random.Random(seed), [], set()
    date = lambda: datetime.date(2020, 1, 1) + datetime.timedelta(days=rng.randrange(2500))
    people = lambda k: rng.sample(NAMES, k)

    def booking():
        who, city, d, k = rng.choice(NAMES), rng.choice(CITIES), date(), rng.randrange(1, 9)
        return (f"{who} booked a room in {city} from {d.day} {d:%B} {d.year} for {k} night{'s' if k > 1 else ''}. Return a JSON object with the keys "
                "\"guest\", \"city\", \"arrival\" (as YYYY-MM-DD) and \"nights\" (an integer).",
                {"guest": who, "city": city, "arrival": d.isoformat(), "nights": k})

    def ordering():
        xs, up = rng.sample(range(-99, 1000), rng.randrange(6, 11)), rng.random() < 0.5
        return (f"Return a JSON array with these integers from {'smallest to largest' if up else 'largest to smallest'}: {', '.join(map(str, xs))}.",
                sorted(xs, reverse=not up))

    def table():
        rows = [(p, rng.randrange(18, 80), rng.choice(CITIES)) for p in people(rng.randrange(3, 6))]
        return ("Turn this table into a JSON array of objects with the keys \"name\", \"age\" (an integer) and \"city\", in the same order.\n\nname,age,city\n"
                + "\n".join(f"{a},{b},{c}" for a, b, c in rows), [{"name": a, "age": b, "city": c} for a, b, c in rows])

    def select():
        rows, limit = [(p, rng.randrange(18, 80)) for p in people(6)], rng.randrange(30, 65)
        return (f"Here are names and ages: {', '.join(f'{a} {b}' for a, b in rows)}. Return a JSON array with the names of the people who are "
                f"older than {limit}, in the order given. If there is nobody, return an empty array.", [a for a, b in rows if b > limit])

    def order():
        rows = [(g, rng.randrange(1, 13), rng.randrange(1, 41)) for g in rng.sample(GOODS, 3)]
        return ("An order: " + "; ".join(f"{q} x {g} at {c} each" for g, q, c in rows) + ". Return a JSON object with the key \"lines\", an array of objects with "
                "\"item\", \"quantity\" and \"cost\" (quantity times price), in the same order, and the key \"total\", the sum of the costs. All numbers are integers.",
                {"lines": [{"item": g, "quantity": q, "cost": q * c} for g, q, c in rows], "total": sum(q * c for _, q, c in rows)})

    def group():
        cities, rows = rng.sample(CITIES, 3), people(6)
        at = cities + [rng.choice(cities) for _ in range(3)]
        rng.shuffle(at)
        return ("Who lives where: " + ", ".join(f"{p} in {c}" for p, c in zip(rows, at)) + ". Return a JSON object whose keys are the cities and whose values are "
                "arrays of the people living there, each in the order given.", {c: [p for p, x in zip(rows, at) if x == c] for c in cities})

    def rename():
        d = {"full_name": rng.choice(NAMES), "yrs": rng.randrange(18, 80), "loc": rng.choice(CITIES), "tmp": rng.randrange(100)}
        return (f"Change this JSON object: rename \"full_name\" to \"name\", \"yrs\" to \"age\" and \"loc\" to \"city\", and remove \"tmp\". Return only the "
                f"new object.\n\n{json.dumps(d)}", {"name": d["full_name"], "age": d["yrs"], "city": d["loc"]})

    def count():
        xs = [rng.choice("ABCD") for _ in range(rng.randrange(8, 14))]
        return (f"Count how often each letter occurs in this list: {' '.join(xs)}. Return a JSON object with the keys \"A\", \"B\", \"C\" and \"D\" and integer "
                "values; use 0 for a letter that does not occur.", {c: xs.count(c) for c in "ABCD"})

    def dates():
        ds = [date() for _ in range(4)]
        return ("Return a JSON array with these dates as YYYY-MM-DD, earliest first: " + "; ".join(f"{d.day} {d:%b} {d.year}" for d in ds) + ".",
                sorted(d.isoformat() for d in ds))

    def nested():
        who, team, city, k = rng.choice(NAMES), rng.choice(["design", "finance", "research", "support"]), rng.choice(CITIES), rng.randrange(2, 30)
        on = rng.random() < 0.5
        return (f"{who} works in the {team} team in {city}, has been there for {k} years and {'works' if on else 'does not work'} part time. Return a JSON object with the "
                "key \"person\", an object with \"name\" and \"part_time\" (a boolean), and the key \"job\", an object with \"team\", \"city\" and \"years\" (an integer).",
                {"person": {"name": who, "part_time": on}, "job": {"team": team, "city": city, "years": k}})

    kinds = [booking, ordering, table, select, order, group, rename, count, dates, nested]
    while len(out) < n:
        kind = kinds[len(out) % len(kinds)]
        prompt, value = kind()
        if prompt not in seen:
            seen.add(prompt)
            out.append({"id": f"structured-{seed}-{len(out):03d}", "domain": "structured", "hidden": True, "prompt": prompt,
                        "verification": {"json_schema": {"const": value}}, "source": f"nafs-aql, made by build_g0_sets.py, {kind.__name__}",
                        "license": "Apache-2.0"})
    return out


def main():
    if "--fetch" in sys.argv:
        fetch()
    choice = {a: [t for t in bi.load("mmlu_pro_part") if t["domain"] == a] for a in ("science", "general")}
    made, more = structured(700, 2032), structured(150, 2033)
    take = lambda name, n, seed: random.Random(seed).sample(bi.load(name), n)
    g0 = take("gsm8k_train_baseline", 1000, 2034) + made + [t for a in choice.values() for t in a[:800]]
    curve = take("gsm8k_train", 150, 2035) + bi.load("mbpp_full_part") + more + [t for a in choice.values() for t in a[800:950]]
    # A question may be in one set only, and in none of the sets that G2 or the regression suite use.
    used = {}
    for name in ("gsm8k", "humaneval_plus", "mbpp_plus", "regression_500", "schema_tasks"):
        for t in bi.load(name):
            used[t["id"]] = used[t["prompt"].strip()] = name
    for name, rows in (("g0_set", g0), ("curve_set", curve)):
        mine = {t["id"] for t in rows} | {t["prompt"].strip() for t in rows}
        assert len(mine) == 2 * len(rows), f"{name} holds a question twice"
        clash = sorted(used[x] for x in mine if x in used)
        assert not clash, f"{name} shares {len(clash)} questions with {set(clash)}"
        used |= {x: name for x in mine}
    for name, rows, seed, want in (("g0_set", g0, 2036, 3300), ("curve_set", curve, 2037, 750)):
        assert len(rows) == want, f"{name}: {len(rows)} questions instead of {want}"
        bi.bd.write(f"{name}_part", rows)
        bi.build(name, [f"{name}_part"], seed)
        os.remove(os.path.join(bi.BENCH, f"{name}_part.jsonl"))


if __name__ == "__main__":
    main()
