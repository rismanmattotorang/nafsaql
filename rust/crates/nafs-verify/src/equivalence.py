# -*- coding: utf-8 -*-
"""Differential testing of code mutants against the reference solution (A-030). Runs inside the sandbox.

For each mutant it prints one line, prefixed with the run's nonce:
  identical   same syntax tree once docstrings are removed, so the mutation touched no code
  different   an input on which the reference returns a value and the mutant does not return an equal one
  same        no such input among the generated ones
  undecided   too few inputs on which the two could be compared
Every input is generated: the ones the tests use are left out, so that the share of mutants rejected by the
tests and also found here measures how good this search is. The search is seeded and bounded by counted lines
of code, not by time, so it gives the same answer on every machine.
"""
import ast, copy, io, itertools, json, math, os, random, sys

N_INPUTS = 1500          # comparable inputs to aim for
N_TRIES = 6000           # inputs to generate at most
MIN_INPUTS = 50          # fewer comparable inputs than this decide nothing
REF_LINES = 20_000       # lines one reference call may run
REF_TOTAL = 1_500_000    # lines all reference calls may run
MAX_SEEDS = 2000         # calls recorded from the tests
MAX_LEAVES = 200         # larger test inputs are not used as seeds
MAX_NUMBER = 1000        # larger numbers only as constants of the code: one line such as 10 ** n can take minutes


class Budget(BaseException):
    pass


class SeedsDone(BaseException):
    pass


class Uncomparable(Exception):
    pass


def load(code):
    ns = {'__name__': 'solution'}
    exec(compile(code, 'solution.py', 'exec'), ns)
    return ns


def bounded(fn, args, lines):
    """Calls fn with a limit on the lines it may run; returns (value, lines used)."""
    used = 0

    def trace(frame, event, arg):
        nonlocal used
        if event == 'line':
            used += 1
            if used > lines:
                raise Budget()
        return trace

    sys.settrace(trace)
    try:
        value = fn(*args)
        if hasattr(value, '__next__'):
            value = list(itertools.islice(value, 10_000))
    finally:
        sys.settrace(None)
    # A function that returns nothing shows its work in its arguments.
    return (('args', args) if value is None else value), used


PLAIN = (bool, int, float, complex, str, bytes, type(None))


def same(a, b):
    """Equality as the tests see it, with room for the last digits of a float."""
    if isinstance(a, float) or isinstance(b, float):
        if not (isinstance(a, (int, float)) and isinstance(b, (int, float))):
            return False
        if a != a or b != b:
            return a != a and b != b
        try:
            return a == b or math.isclose(a, b, rel_tol=1e-9, abs_tol=1e-9)
        except OverflowError:
            return False
    if isinstance(a, (list, tuple)) and isinstance(b, (list, tuple)):
        return (isinstance(a, tuple) == isinstance(b, tuple) and len(a) == len(b)
                and all(same(x, y) for x, y in zip(a, b)))
    if isinstance(a, dict) and isinstance(b, dict):
        return a.keys() == b.keys() and all(same(a[k], b[k]) for k in a)
    if a == b:
        return True
    for v in (a, b):
        if not isinstance(v, PLAIN + (list, tuple, dict, set, frozenset)) and type(v).__eq__ is object.__eq__:
            raise Uncomparable()
    return False


def leaves(v):
    if isinstance(v, dict):
        return 1 + sum(leaves(k) + leaves(x) for k, x in v.items())
    if isinstance(v, (list, tuple, set, frozenset)):
        return 1 + sum(leaves(x) for x in v)
    return 1 + len(v) // 20 if isinstance(v, (str, bytes)) else 1


def numbers_up_to(v, top):
    if isinstance(v, dict):
        return all(numbers_up_to(k, top) and numbers_up_to(x, top) for k, x in v.items())
    if isinstance(v, (list, tuple, set, frozenset)):
        return all(numbers_up_to(x, top) for x in v)
    return not isinstance(v, (int, float)) or abs(v) <= top


def collect(v, ints, strs):
    """Numbers and strings already in the input, with the sizes and sums a comparison may look at."""
    if isinstance(v, bool):
        return
    if isinstance(v, (int, float)):
        ints.append(v)
    elif isinstance(v, str):
        ints.append(len(v))
        strs.append(v[:40])
    elif isinstance(v, (list, tuple, set, frozenset, dict)):
        ints.append(len(v))
        items = ordered(v) if isinstance(v, (set, frozenset)) else list(v.values() if isinstance(v, dict) else v)
        if items and all(type(x) in (int, float) for x in items):
            ints.append(sum(items))
        for x in items:
            collect(x, ints, strs)


def bulk(v):
    """Work hidden in a large value, in lines: a page-long number takes one line and much time."""
    if isinstance(v, int):
        return v.bit_length() // 16
    return len(v) // 16 if isinstance(v, (str, bytes, list, tuple)) else 0


def ordered(s):
    return sorted(s, key=repr)


class Generator:
    def __init__(self, seeds, tree, rng):
        self.rng = rng
        small = [a for a in seeds if numbers_up_to(a, MAX_NUMBER)]
        self.seeds = small if len(small) >= 5 else seeds
        self.ints, self.strs = [0, 1, 2], []
        for n in ast.walk(tree):
            if isinstance(n, ast.Constant):
                if type(n.value) in (int, float) and abs(n.value) < 1e9:
                    self.ints += [n.value, n.value + 1, n.value - 1]
                elif isinstance(n.value, str) and len(n.value) <= 20:
                    self.strs.append(n.value)
        chars = {c for s in self.strs for c in s}
        for a in seeds[:50]:
            found = []
            collect(a, [], found)
            chars.update(c for s in found for c in s)
        self.chars = sorted(chars | set('aAzZ09 '))

    def number(self, v, near):
        r = self.rng
        k = r.randrange(6)
        if k == 0:
            n = v + r.choice((1, -1))
        elif k == 1:
            n = r.choice(near)
        elif k == 2:
            n = r.choice(self.ints)
        elif k == 3:
            n = r.randint(-10, 10)
        elif k == 4:
            n = -v
        else:
            span = 2 * max(5, abs(int(v))) if abs(v) <= MAX_NUMBER else MAX_NUMBER
            n = r.randint(-span, span)
        if not abs(n) <= MAX_NUMBER and n not in self.ints:
            n = r.randint(-MAX_NUMBER, MAX_NUMBER)
        if isinstance(v, float):
            return float(n) + (r.choice((0.0, 0.0, 0.5)))
        return int(n)

    def text(self, v, near):
        r = self.rng
        k = r.randrange(8)
        i = r.randrange(len(v) + 1)
        if k == 0:
            return v[:i] + v[i + 1:]
        if k == 1:
            return v[:i] + r.choice(self.chars) + v[i:]
        if k == 2:
            return v[:i] + r.choice(self.chars) + v[i + 1:]
        if k == 3:
            return v[:i] + v[max(0, i - 1):]
        if k == 4:
            return v[i:] + v[:i]
        if k == 5:
            return r.choice(near) if near else ''
        if k == 6:
            return v[:i] + r.choice(self.strs or self.chars) + v[i:]
        return ''.join(r.choice(v or self.chars) for _ in range(r.randint(0, 8)))

    def items(self, v, near, resize=True):
        r = self.rng
        v = list(v)
        if not v:
            return v
        i, j = r.randrange(len(v)), r.randrange(len(v))
        k = r.randrange(9) if resize else r.choice((4, 5, 6, 7, 8))
        if k == 0:
            del v[i]
        elif k == 1:
            v.insert(j, copy.deepcopy(v[i]))
        elif k == 2:
            v.insert(j, self.change(v[i], near))
        elif k == 3:
            v = v[:r.randint(0, min(4, len(v)))]
        elif k == 4:
            v[j] = copy.deepcopy(v[i])
        elif k == 5:
            v[i], v[j] = v[j], v[i]
        else:
            v[i] = self.change(v[i], near)
        return v

    def change(self, v, near):
        """A value of the same type and, for tuples, the same shape."""
        ints, strs = near
        if isinstance(v, bool):
            return not v
        if isinstance(v, (int, float)):
            return self.number(v, ints)
        if isinstance(v, str):
            return self.text(v, strs)
        if type(v) is list:
            return self.items(v, near)
        if type(v) is tuple:
            return tuple(self.items(v, near, self.rng.random() < 0.3))
        if type(v) in (set, frozenset):
            return type(v)(self.items(ordered(v), near))
        if type(v) is dict and v:
            d = copy.deepcopy(v)
            keys = list(d)
            k = self.rng.choice(keys)
            if self.rng.random() < 0.25:
                del d[k]
            else:
                d[k] = self.change(d[k], near)
            return d
        return copy.deepcopy(v)

    def grid(self):
        """Every small combination, for functions of one to three whole numbers."""
        arity = {len(a) for a in self.seeds}
        if len(arity) != 1 or not all(type(x) is int for a in self.seeds for x in a):
            return
        n = arity.pop()
        span = {1: range(-3, 200), 2: range(-2, 18), 3: range(-1, 7)}.get(n)
        if span is not None:
            yield from itertools.product(span, repeat=n)

    def inputs(self):
        yield from self.grid()
        for _ in range(N_TRIES):
            args = list(copy.deepcopy(self.rng.choice(self.seeds)))
            if not args:
                return
            for _ in range(self.rng.choice((1, 1, 2, 3))):
                ints, strs = [], []
                collect(args, ints, strs)
                i = self.rng.randrange(len(args))
                args[i] = self.change(args[i], (ints or self.ints, strs))
            yield tuple(args)


def record(job, ns, entry):
    """The calls the tests make, as starting points for the search."""
    seeds, seen = [], set()
    fn = ns[entry]

    def recorder(*args, **kw):
        if not kw:
            key = repr(args)
            if key not in seen:
                seen.add(key)
                if leaves(args) <= MAX_LEAVES:
                    seeds.append(copy.deepcopy(args))
                if len(seen) >= MAX_SEEDS:
                    raise SeedsDone()
        return fn(*args, **kw)

    env = dict(ns)
    env[entry] = recorder
    for src in job['tests']:
        try:
            exec(compile(src, 'test', 'exec'), env)
        except SeedsDone:
            break
        except Exception:
            pass
    return seeds, seen


def find_entry(tree, tests):
    """The last function of the reference that the tests call by name."""
    called = {n.func.id for src in tests for n in ast.walk(ast.parse(src))
              if isinstance(n, ast.Call) and isinstance(n.func, ast.Name)}
    return [n.name for n in tree.body if isinstance(n, ast.FunctionDef) and n.name in called][-1]


def strip(code):
    tree = ast.parse(code)
    for n in ast.walk(tree):
        if isinstance(n, (ast.Module, ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            b = n.body
            if b and isinstance(b[0], ast.Expr) and isinstance(b[0].value, ast.Constant) and isinstance(b[0].value.value, str):
                n.body = b[1:] or [ast.Pass()]
    return tree


def reference_runs(job, tree):
    """Inputs on which two separate copies of the reference return equal values, with that value."""
    entry = job['entry']
    ref_ns, twin_ns = load(job['reference']), load(job['reference'])
    seeds, seen = record(job, load(job['reference']), entry)
    runs, total = [], 0
    if not seeds:
        return runs
    for args in Generator(seeds, tree, random.Random(job['task'])).inputs():
        if len(runs) >= N_INPUTS or total >= REF_TOTAL:
            break
        key = repr(args)
        if key in seen:
            continue
        seen.add(key)
        try:
            value, used = bounded(ref_ns[entry], copy.deepcopy(args), REF_LINES)
            value = copy.deepcopy(value)
            total += used + bulk(value)
            twin, _ = bounded(twin_ns[entry], copy.deepcopy(args), REF_LINES)
            if same(value, twin):
                runs.append((args, value, used))
        except Budget:
            total += REF_LINES
        except Exception:
            # The reference rejects this input, so it says nothing about the right answer.
            total += 100
    return runs


def unchanged(code, tree):
    try:
        return ast.dump(strip(code)) == ast.dump(tree)
    except SyntaxError:
        return False


def judge(code, job, runs):
    try:
        fn = load(code)[job['entry']]
    except Exception as e:
        return {'verdict': 'different', 'got': type(e).__name__, 'inputs': 0}
    compared = 0
    for args, value, used in runs:
        try:
            got, _ = bounded(fn, copy.deepcopy(args), max(100 * used, 50_000))
            equal = same(value, got)
            shown = repr(got)[:200]
        except Uncomparable:
            continue
        except Budget:
            equal, shown = False, 'did not finish'
        except Exception as e:
            equal, shown = False, type(e).__name__
        compared += 1
        if not equal:
            return {'verdict': 'different', 'inputs': compared, 'input': repr(args)[:200],
                    'expected': repr(value)[:200], 'got': shown}
    return {'verdict': 'same' if compared >= MIN_INPUTS else 'undecided', 'inputs': compared}


def main():
    nonce = sys.stdin.readline().strip()
    out = sys.stdout

    def say(row):
        out.write('\n%s %s\n' % (nonce, json.dumps(row)))
        out.flush()

    here = os.path.dirname(os.path.abspath(__file__))
    with open(os.path.join(here, 'job.json'), encoding='utf-8') as f:
        job = json.load(f)
    sys.stdout = sys.stderr = io.StringIO()
    tree = strip(job['reference'])
    # Needs no run of the reference, so it also settles tasks whose reference is too slow to compare.
    changed = []
    for m in job['mutants']:
        if unchanged(m['code'], tree):
            say({'id': m['id'], 'verdict': 'identical'})
        else:
            changed.append(m)
    if not changed:
        return
    job['entry'] = job['entry'] or find_entry(tree, job['tests'])
    runs = reference_runs(job, tree)
    for m in changed:
        say({'id': m['id'], 'verdict': 'started'})
        say(dict(judge(m['code'], job, runs), id=m['id']))


main()
