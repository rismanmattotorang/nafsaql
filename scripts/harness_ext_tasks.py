"""Tasks for scripts/harness_ext_ab.py: modules of over 80 lines with named broken functions.

The older A/B tasks (scripts/harness_ab.py) hold one short function, and the agent only offers a patch for a file over
`whole_max_lines` (80) lines, so on them a patch can never miss (FR-478) and the transcript seldom outgrows its budget
(FR-473). Here each task is a module of ten helpers of which one or two are broken. Everything is fixed by the module
number, so a run can be repeated. `python3 -I scripts/harness_ext_tasks.py` checks the set itself: every correct function
passes its tests, every broken one fails them, and every module has over 80 lines and under 6,000 bytes (a longer file
would be shown to the model shortened).
"""
import random
import textwrap

# name, correct source, (text, its broken replacement), tests
F = []


def add(src, good, bad, *tests):
    src = textwrap.dedent(src).strip("\n") + "\n"
    assert src.count(good) == 1, (src.split("(")[0], good, src.count(good))
    F.append({"name": src.split("(")[0][4:], "good": src, "bad": src.replace(good, bad), "tests": list(tests)})


add('''
def chunk(items, size):
    """Split items into lists of `size`; the last one may be shorter."""
    if size < 1:
        raise ValueError("size must be at least 1")
    out = []
    for start in range(0, len(items), size):
        out.append(list(items[start:start + size]))
    return out
''', "range(0, len(items), size)", "range(0, len(items) - size, size)",
    "assert chunk([1, 2, 3, 4, 5], 2) == [[1, 2], [3, 4], [5]]", "assert chunk([1, 2], 2) == [[1, 2]]", "assert chunk([], 3) == []")
add('''
def merge_intervals(intervals):
    """Merge overlapping or touching [start, end] pairs; the result is sorted by start."""
    merged = []
    for start, end in sorted(intervals):
        if merged and start <= merged[-1][1]:
            merged[-1][1] = max(merged[-1][1], end)
        else:
            merged.append([start, end])
    return merged
''', "max(merged[-1][1], end)", "end",
    "assert merge_intervals([[1, 10], [2, 3]]) == [[1, 10]]", "assert merge_intervals([[5, 6], [1, 2], [2, 4]]) == [[1, 4], [5, 6]]")
add('''
def to_roman(number):
    """Write 1..3999 as a Roman numeral with the subtractive forms (4 is IV, 9 is IX)."""
    values = [(1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"),
              (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")]
    out = ""
    for value, sign in values:
        while number >= value:
            out += sign
            number -= value
    return out
''', '(10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")', '(10, "X"), (5, "V"), (1, "I")',
    "assert to_roman(4) == 'IV'", "assert to_roman(1994) == 'MCMXCIV'", "assert to_roman(8) == 'VIII'")
add('''
def parse_duration(text):
    """Read '1h30m', '45s' or '2h5s' and return the number of seconds."""
    units = {"h": 3600, "m": 60, "s": 1}
    total = 0
    digits = ""
    for char in text:
        if char.isdigit():
            digits += char
        else:
            total += int(digits) * units[char]
            digits = ""
    return total
''', '''            total += int(digits) * units[char]
            digits = ""
''', '''            total += int(digits) * units[char]
''',
    "assert parse_duration('45s') == 45", "assert parse_duration('1h30m') == 5400", "assert parse_duration('2h5s') == 7205")
add('''
def word_counts(text):
    """Count each word in lower case, without the punctuation .,!?;: around it."""
    counts = {}
    for word in text.split():
        word = word.strip(".,!?;:").lower()
        if word:
            counts[word] = counts.get(word, 0) + 1
    return counts
''', 'word.strip(".,!?;:").lower()', 'word.lower()',
    "assert word_counts('Hi, hi!') == {'hi': 2}", "assert word_counts('a - b') == {'a': 1, '-': 1, 'b': 1}", "assert word_counts('so... so') == {'so': 2}")
add('''
def find_index(sorted_items, target):
    """Binary search: the index of target in sorted_items, or -1 when it is absent."""
    low, high = 0, len(sorted_items) - 1
    while low <= high:
        middle = (low + high) // 2
        if sorted_items[middle] == target:
            return middle
        if sorted_items[middle] < target:
            low = middle + 1
        else:
            high = middle - 1
    return -1
''', "while low <= high:", "while low < high:",
    "assert find_index([1, 3, 5, 7], 7) == 3", "assert find_index([2], 2) == 0", "assert find_index([1, 3, 5], 4) == -1")
add('''
def flatten(nested):
    """Flatten lists nested to any depth into one list, keeping the order."""
    flat = []
    for item in nested:
        if isinstance(item, list):
            flat.extend(flatten(item))
        else:
            flat.append(item)
    return flat
''', "flat.extend(flatten(item))", "flat.extend(item)",
    "assert flatten([1, [2, [3, [4]]], 5]) == [1, 2, 3, 4, 5]", "assert flatten([[], [[]]]) == []")
add('''
def wrap_words(text, width):
    """Pack words greedily into lines of at most `width` characters."""
    lines = []
    line = ""
    for word in text.split():
        if line and len(line) + 1 + len(word) > width:
            lines.append(line)
            line = word
        else:
            line = f"{line} {word}".strip()
    if line:
        lines.append(line)
    return lines
''', "len(line) + 1 + len(word) > width", "len(line) + len(word) >= width - 1",
    "assert wrap_words('aaa bbb ccc', 7) == ['aaa bbb', 'ccc']", "assert wrap_words('one two', 3) == ['one', 'two']", "assert wrap_words('', 5) == []",
    "assert wrap_words('the quick brown fox', 9) == ['the quick', 'brown fox']")
add('''
def moving_average(values, window):
    """The mean of every full window of `window` neighbours, in order."""
    if window < 1 or window > len(values):
        return []
    total = sum(values[:window])
    means = [total / window]
    for i in range(window, len(values)):
        total += values[i] - values[i - window]
        means.append(total / window)
    return means
''', "values[i] - values[i - window]", "values[i] - values[i - window + 1]",
    "assert moving_average([1, 2, 3, 4], 2) == [1.5, 2.5, 3.5]", "assert moving_average([4, 0, 8, 0], 2) == [2.0, 4.0, 4.0]", "assert moving_average([1], 2) == []")
add('''
def rotate_clockwise(matrix):
    """Return the matrix turned 90 degrees clockwise."""
    if not matrix:
        return []
    rows, columns = len(matrix), len(matrix[0])
    turned = []
    for column in range(columns):
        turned.append([matrix[row][column] for row in range(rows - 1, -1, -1)])
    return turned
''', "range(rows - 1, -1, -1)", "range(rows)",
    "assert rotate_clockwise([[1, 2], [3, 4]]) == [[3, 1], [4, 2]]", "assert rotate_clockwise([[1, 2, 3]]) == [[1], [2], [3]]")
add('''
def balanced(text):
    """Whether the brackets (), [] and {} in text are closed in the right order."""
    pairs = {")": "(", "]": "[", "}": "{"}
    stack = []
    for char in text:
        if char in "([{":
            stack.append(char)
        elif char in pairs:
            if not stack or stack.pop() != pairs[char]:
                return False
    return not stack
''', "return not stack", "return True",
    "assert balanced('a(b[c]{d})')", "assert not balanced('(()')", "assert not balanced('(]')", "assert not balanced(')')")
add('''
def caesar(text, shift):
    """Shift each ASCII letter `shift` places, wrapping round and keeping its case."""
    out = []
    for char in text:
        if "a" <= char <= "z":
            out.append(chr((ord(char) - 97 + shift) % 26 + 97))
        elif "A" <= char <= "Z":
            out.append(chr((ord(char) - 65 + shift) % 26 + 65))
        else:
            out.append(char)
    return "".join(out)
''', "chr((ord(char) - 65 + shift) % 26 + 65)", "chr(ord(char) + shift)",
    "assert caesar('xyz', 3) == 'abc'", "assert caesar('XYZ!', 3) == 'ABC!'", "assert caesar('Ab', -1) == 'Za'")
add('''
def top_items(counts, limit):
    """The `limit` most frequent keys of counts, ties in alphabetical order."""
    ranked = sorted(counts.items(), key=lambda pair: (-pair[1], pair[0]))
    return [key for key, _ in ranked[:limit]]
''', "key=lambda pair: (-pair[1], pair[0])", "key=lambda pair: pair[1], reverse=True",
    "assert top_items({'b': 2, 'a': 2, 'c': 5}, 2) == ['c', 'a']", "assert top_items({}, 3) == []")
add('''
def run_lengths(text):
    """Encode runs of equal characters as count then character: 'aaab' gives '3a1b'."""
    out = ""
    count = 0
    for i, char in enumerate(text):
        count += 1
        if i + 1 == len(text) or text[i + 1] != char:
            out += f"{count}{char}"
            count = 0
    return out
''', '''            out += f"{count}{char}"
            count = 0
''', '''            out += f"{count}{char}"
            count = 1
''',
    "assert run_lengths('aaab') == '3a1b'", "assert run_lengths('') == ''", "assert run_lengths('abbc') == '1a2b1c'")
add('''
def parse_query(query):
    """Read 'a=1&b=2&a=3' into lists of values by key: {'a': ['1', '3'], 'b': ['2']}."""
    values = {}
    for part in query.split("&"):
        if not part:
            continue
        key, _, value = part.partition("=")
        values.setdefault(key, []).append(value)
    return values
''', "values.setdefault(key, []).append(value)", "values[key] = [value]",
    "assert parse_query('a=1&b=2&a=3') == {'a': ['1', '3'], 'b': ['2']}", "assert parse_query('') == {}", "assert parse_query('x=a=b') == {'x': ['a=b']}")
add('''
def compare_versions(left, right):
    """-1, 0 or 1 as version `left` is older, equal or newer; '1.2' equals '1.2.0'."""
    a = [int(part) for part in left.split(".")]
    b = [int(part) for part in right.split(".")]
    width = max(len(a), len(b))
    a += [0] * (width - len(a))
    b += [0] * (width - len(b))
    return (a > b) - (a < b)
''', '''    a += [0] * (width - len(a))
    b += [0] * (width - len(b))
''', "",
    "assert compare_versions('1.2', '1.2.0') == 0", "assert compare_versions('1.10', '1.9') == 1", "assert compare_versions('1.0.1', '1.1') == -1")
add('''
def longest_common_prefix(words):
    """The longest text every word starts with ('' for no words)."""
    if not words:
        return ""
    prefix = words[0]
    for word in words[1:]:
        while not word.startswith(prefix):
            prefix = prefix[:-1]
    return prefix
''', "while not word.startswith(prefix):", "if not word.startswith(prefix):",
    "assert longest_common_prefix(['flower', 'flow', 'flight']) == 'fl'", "assert longest_common_prefix(['a', 'b']) == ''", "assert longest_common_prefix([]) == ''")
add('''
def split_bill(total_cents, people):
    """Shares in cents that add up to the total; the first people pay the odd cents."""
    share, odd = divmod(total_cents, people)
    return [share + 1 if i < odd else share for i in range(people)]
''', "share + 1 if i < odd else share", "share",
    "assert split_bill(100, 3) == [34, 33, 33]", "assert split_bill(90, 3) == [30, 30, 30]", "assert sum(split_bill(101, 7)) == 101")
add('''
def transpose_text(rows):
    """Columns of the rows as strings; a short row counts as padded with spaces."""
    if not rows:
        return []
    width = max(len(row) for row in rows)
    padded = [row.ljust(width) for row in rows]
    return ["".join(row[i] for row in padded) for i in range(width)]
''', "max(len(row) for row in rows)", "min(len(row) for row in rows)",
    "assert transpose_text(['ab', 'c']) == ['ac', 'b ']", "assert transpose_text([]) == []")
add('''
def days_in_month(year, month):
    """Days in a month of the Gregorian calendar (1900 was no leap year, 2000 was)."""
    if month == 2:
        leap = year % 4 == 0 and (year % 100 != 0 or year % 400 == 0)
        return 29 if leap else 28
    return 30 if month in (4, 6, 9, 11) else 31
''', "year % 4 == 0 and (year % 100 != 0 or year % 400 == 0)", "year % 4 == 0",
    "assert days_in_month(1900, 2) == 28", "assert days_in_month(2000, 2) == 29", "assert days_in_month(2023, 4) == 30")
add('''
def prime_factors(number):
    """The prime factors of number in ascending order, repeated as often as they divide it."""
    factors = []
    divisor = 2
    while divisor * divisor <= number:
        while number % divisor == 0:
            factors.append(divisor)
            number //= divisor
        divisor += 1
    if number > 1:
        factors.append(number)
    return factors
''', '''    if number > 1:
        factors.append(number)
''', "",
    "assert prime_factors(12) == [2, 2, 3]", "assert prime_factors(13) == [13]", "assert prime_factors(1) == []", "assert prime_factors(64) == [2] * 6")
add('''
def group_by_length(words):
    """Words by length, each group sorted and without repeats."""
    groups = {}
    for word in words:
        groups.setdefault(len(word), set()).add(word)
    return {size: sorted(group) for size, group in groups.items()}
''', '''        groups.setdefault(len(word), set()).add(word)
    return {size: sorted(group) for size, group in groups.items()}
''', '''        groups.setdefault(len(word), []).append(word)
    return groups
''',
    "assert group_by_length(['bb', 'a', 'aa', 'bb']) == {2: ['aa', 'bb'], 1: ['a']}", "assert group_by_length([]) == {}")
add('''
def spiral(matrix):
    """The items of a rectangular matrix read clockwise from the top left inwards."""
    rows = [list(row) for row in matrix]
    out = []
    while rows:
        out.extend(rows.pop(0))
        rows = [list(row) for row in zip(*rows)][::-1]
    return out
''', "zip(*rows)][::-1]", "zip(*rows)]",
    "assert spiral([[1, 2, 3], [4, 5, 6], [7, 8, 9]]) == [1, 2, 3, 6, 9, 8, 7, 4, 5]", "assert spiral([]) == []")
add('''
def title_case(text):
    """Capitalise each word except a, an, and, of, the, to; the first word always."""
    small = {"a", "an", "and", "of", "the", "to"}
    words = text.lower().split()
    out = []
    for i, word in enumerate(words):
        if i > 0 and word in small:
            out.append(word)
        else:
            out.append(word.capitalize())
    return " ".join(out)
''', "if i > 0 and word in small:", "if word in small:",
    "assert title_case('the lord OF the rings') == 'The Lord of the Rings'", "assert title_case('') == ''")


def module(i, broken, helpers=10):
    """Module `i`: `helpers` functions, `broken` of them wrong. Bugs rotate so that every one is used equally often."""
    rng = random.Random(1000 * broken + i)
    first = [F[(i * broken + k * 7) % len(F)] for k in range(broken)]
    bad = list({f["name"]: f for f in first}.values())
    assert len(bad) == broken
    rest = [f for f in F if f not in bad]
    rng.shuffle(rest)
    chosen = bad + rest[:helpers - broken]
    rng.shuffle(chosen)
    while sum(f["good"].count("\n") + 2 for f in chosen) < 92:
        chosen.append(next(f for f in rest if f not in chosen))
    names = [f["name"] for f in chosen if f in bad]
    src = "\n\n".join(f["bad"] if f in bad else f["good"] for f in chosen)
    wrong = " and ".join(names) + (" does not do what its docstring says. Fix it" if broken == 1 else " do not do what their docstrings say. Fix them")
    return {"name": f"module{broken}_{i:02d}", "broken": names, "files": {"solution.py": src},
            "task": f"solution.py is a module of small helpers. {wrong} in solution.py and leave the other functions as they are.",
            # The broken functions' tests come first: the evidence shown is the first failure.
            "tests": [t for f in chosen if f in bad for t in f["tests"]] + [f["tests"][0] for f in chosen if f not in bad],
            "solved": "\n\n".join(f["good"] for f in chosen)}


MODULES = [module(i, 1) for i in range(24)] + [module(i, 2) for i in range(16)]


if __name__ == "__main__":
    def ok(src, tests):
        env = {}
        exec(src, env)
        try:
            for t in tests:
                exec(t, env)
        except Exception:
            return False
        return True
    for f in F:
        assert ok(f["good"], f["tests"]), f["name"]
        assert not ok(f["bad"], f["tests"]), f["name"]
    for m in MODULES:
        src = m["files"]["solution.py"]
        assert ok(m["solved"], m["tests"]) and not ok(src, m["tests"]), m["name"]
        assert 80 < src.count("\n") and len(src) < 6000, (m["name"], src.count("\n"), len(src))
    sizes = [len(m["files"]["solution.py"]) for m in MODULES]
    print(len(F), "functions", len(MODULES), "modules", min(sizes), max(sizes), "bytes")
