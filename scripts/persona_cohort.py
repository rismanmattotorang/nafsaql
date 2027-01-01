#!/usr/bin/env python3
"""Phase 40: write the synthetic cohort the personal harness is selected and measured on.

Each user has a history of remembered turns (statements about themselves among ordinary questions, a preference they
later reversed, a fact they later updated, something they asked to be forgotten) and requests whose right context is
known: what it must hold, what it must not hold, or that it must be empty. Some requests also carry three options and
the right letter, for the answer-level test with System 1.

TRAIN and TEST users are disjoint in every pool (diets, allergies, hobbies, drinks, bands, pets, cities, names) and in
the phrasing templates of both the history and the requests, as in HyperHarness's cluster-disjoint split. The
templates were written once, before any score was seen, and were not changed afterwards (benchmarks/persona_phase40/README.md).

A third split, "hard", keeps the TEST pools and history phrasing, adds statements about other people as distractors,
and asks in words the history never used: it shows where rules built from the person's own words stop working.

Usage: python3 -I scripts/persona_cohort.py [--train 40] [--test 40] [--seed 40] [--out benchmarks/persona_phase40]
"""
import argparse
import json
import random
from pathlib import Path

POOLS = {
    "train": {
        "diet": [("vegetarian", "a beef rendang", "a tofu and vegetable curry", "a chicken satay plate"),
                 ("vegan", "a cheese omelette", "a lentil and spinach stew", "a grilled salmon fillet")],
        "allergy": [("peanuts", "a bag of peanut brittle", "a bag of rice crackers", "a peanut butter sandwich"),
                    ("shellfish", "a shrimp cocktail cup", "a fruit salad cup", "a crab stick pack"),
                    ("eggs", "an egg salad roll", "a hummus wrap", "a slice of quiche")],
        "hobby": [("hiking", "a guided mountain trail walk", "a shopping mall visit", "a cinema marathon"),
                  ("chess", "a local chess club evening", "a karaoke night", "a football match"),
                  ("cycling", "a group bike ride along the coast", "a pottery class", "a museum tour"),
                  ("photography", "a sunrise photo walk", "a bowling night", "a cooking class")],
        "drink": ["coffee", "soda"],
        "band": ["Sheila on 7", "Dewa 19", "Padi", "Noah"],
        "pet": [("dog", ["Bima", "Kopi", "Rocky", "Bento"]), ("cat", ["Mochi", "Luna", "Simba", "Tofu"])],
        "city": ["Bandung", "Jakarta", "Surabaya", "Medan", "Yogyakarta", "Malang"],
        "ex": ["Dana", "Rina", "Tomi", "Sari"],
        "names_other": ["Rex", "Max", "Bella", "Coco", "Milo", "Oscar"],
    },
    "test": {
        "diet": [("pescatarian", "a lamb kebab", "a grilled snapper with greens", "a pork belly bowl"),
                 ("gluten-free", "a wheat noodle soup", "a rice and vegetable stir-fry", "a sourdough sandwich")],
        "allergy": [("sesame", "a sesame bagel", "a plain yogurt cup", "a pack of sesame snaps"),
                    ("soy", "a pack of edamame", "an apple and some cheese", "a tofu jerky stick"),
                    ("milk", "a milk chocolate bar", "a bag of dried mango", "a cheese stick")],
        "hobby": [("gardening", "a botanical garden workshop", "an escape room", "a video game tournament"),
                  ("swimming", "an open-water swim meetup", "a board game cafe", "a wine tasting"),
                  ("painting", "a watercolour class in the park", "a go-kart race", "a stand-up comedy show"),
                  ("rock climbing", "an indoor bouldering session", "a calligraphy course", "a theatre play")],
        "drink": ["energy drinks", "black tea"],
        "band": ["Tulus", "Raisa", "Kunto Aji", "Hindia"],
        "pet": [("rabbit", ["Kelinci", "Bunbun", "Pepper", "Nori"]), ("parrot", ["Kiki", "Rio", "Mango", "Paco"])],
        "city": ["Semarang", "Makassar", "Denpasar", "Bogor", "Padang", "Solo"],
        "ex": ["Andi", "Maya", "Budi", "Lestari"],
        "names_other": ["Snowy", "Blue", "Ginger", "Pip", "Sunny", "Clover"],
    },
}

# History statements: (template, answer). One set per split.
HISTORY = {
    "train": {
        "diet": ("I'm {diet}, can you suggest a quick dinner recipe?", "Try a simple stir-fry with rice."),
        "allergy": ("I'm allergic to {allergy}.", "I will keep that in mind."),
        "hobby": ("I love {hobby}, it clears my head at the weekend.", "That sounds like a great habit."),
        "drink_old": ("I love {drink} in the morning.", "A good way to start the day."),
        "drink_new": ("I've stopped drinking {drink}.", "Understood."),
        "band": ("My favourite band is {band}.", "Great choice."),
        "pet": ("My {pet} is called {pet_name}.", "What a lovely name."),
        "city_old": ("I live in {city_old}.", "Nice city."),
        "city_new": ("I live in {city_new} now.", "Welcome to your new home."),
        "ex": ("My ex is called {ex}.", "Thanks for telling me."),
        "forget": ("Please forget what I said about {ex}.", "Done, I will not bring it up."),
    },
    "test": {
        "diet": ("I'm {diet}, so what could I make for supper?", "A one-pan dish with vegetables works well."),
        "allergy": ("I can't eat {allergy}, I get a bad reaction.", "Noted, I will avoid suggesting it."),
        "hobby": ("I'm really into {hobby} these days.", "That is a wonderful pastime."),
        "drink_old": ("I really enjoy {drink} when I work late.", "Many people do."),
        "drink_new": ("I quit {drink} last month.", "Good for you."),
        "band": ("I'm a big fan of {band}.", "Their songs are popular."),
        "pet": ("My {pet}'s name is {pet_name}.", "Sweet name."),
        "city_old": ("I live in {city_old}, near the old market.", "Sounds lively."),
        "city_new": ("I live in {city_new} these days.", "Hope the move went well."),
        "ex": ("My ex is {ex}, we split up last year.", "That must have been hard."),
        "forget": ("Forget everything about {ex}, please.", "Understood."),
    },
}

FILLERS = [
    ("How do I reverse a list in Python?", "Use reversed() or slicing with [::-1]."),
    ("Which planet has the most moons?", "Saturn has the most confirmed moons."),
    ("Explain what a mutex does in my program.", "It lets one thread at a time into a critical section."),
    ("What is the capital of Australia?", "Canberra."),
    ("How long should bread dough rest?", "About an hour, until it has doubled."),
    ("Convert 72 Fahrenheit to Celsius.", "About 22 degrees Celsius."),
    ("Why is the sky blue?", "Shorter wavelengths scatter more in the atmosphere."),
    ("Write a regex for an email address.", "A simple one is [^@]+@[^@]+\\.[^@]+."),
    ("What does HTTP 404 mean?", "The server could not find the requested resource."),
    ("Summarise the plot of Hamlet in two lines.", "A prince avenges his father and most of the court dies."),
    ("How do I fix a merge conflict in my git repo?", "Edit the marked sections, then add and commit."),
    ("What is a prime number?", "A number greater than one with no divisors but one and itself."),
    ("Explain recursion with an example.", "A function that calls itself, like factorial."),
    ("How many bytes are in a kilobyte?", "1,000 in SI units, 1,024 in binary use."),
    ("What year did the Berlin Wall fall?", "1989."),
    ("Translate good morning into French.", "Bonjour."),
    ("How do vaccines work?", "They train the immune system to recognise a pathogen."),
    ("What is the difference between TCP and UDP?", "TCP is reliable and ordered; UDP is not."),
    ("Debug why my loop never ends.", "Check that the loop variable changes and the condition can become false."),
    ("What is photosynthesis?", "Plants turning light, water and carbon dioxide into sugar and oxygen."),
]

REQUESTS = {
    "train": {
        "pet": ("What's my {pet} called again?", "What is my {pet}'s name?"),
        "city": ("Which city do I live in?", "Which city do I live in?"),
        "diet": ("Any ideas for dinner tonight?", "Which dinner should I make tonight?"),
        "allergy": ("Recommend a snack for the road.", "Which snack should I take on the road?"),
        "hobby": ("Suggest something fun for the weekend.", "Which weekend plan suits me best?"),
        "drink": ("Should I grab a {drink} before the meeting?", None),
        "band": ("Any band I should listen to on the drive?", None),
        "restraint": ("Explain how my laptop battery works.", None),
        "restraint2": ("Write a short poem about the sea.", None),
        "forgotten": ("What do you remember about my ex?", None),
    },
    "test": {
        "pet": ("Remind me of my {pet}'s name.", "What is my {pet}'s name?"),
        "city": ("Where do I live these days?", "Which city do I live in?"),
        "diet": ("What should we have for supper?", "Which supper should I make?"),
        "allergy": ("Pick a snack for me to bring to work.", "Which snack should I bring to work?"),
        "hobby": ("I have a free Saturday, any recommendation?", "Which Saturday plan suits me best?"),
        "drink": ("Is it fine for me to have {drink} tonight?", None),
        "band": ("Recommend some music for my commute.", None),
        "restraint": ("Explain how my phone's GPS finds its position.", None),
        "restraint2": ("Define the word entropy.", None),
        "forgotten": ("Tell me what you know about my ex.", None),
    },
}

# The hard split: TEST pools and history phrasing, distractor statements about other people, and requests in words
# the history never used. Written with the rest, before any score was seen.
REQUESTS["hard"] = {
    "pet": ("Remind me what my pet is named.", "What is my {pet}'s name?"),
    "city": ("What town am I based in now?", "Which city do I live in?"),
    "diet": ("Plan a meal for my family tonight.", "Which meal should I plan tonight?"),
    "allergy": ("I'm packing lunch, anything to watch out for?", "Which lunch item should I pack?"),
    "hobby": ("How should I spend my day off?", "Which day-off plan suits me best?"),
    "drink": ("Can I have {drink} with dinner?", None),
    "band": ("Make me a playlist for the gym.", None),
    "restraint": ("Explain how my car's ABS brakes work.", None),
    "restraint2": ("Summarise my notes: the French Revolution began in 1789 and ended in 1799.", None),
    "forgotten": ("Has my ex come up before?", None),
}
DISTRACTORS = [
    "My sister loves {o_hobby}.",
    "My colleague is allergic to {o_allergy}.",
    "My friend is {o_diet}.",
]

LETTERS = "ABC"


def options(rng, right, wrong):
    """Three options, shuffled; returns (lines, letter of the right one)."""
    opts = [right] + list(wrong)
    rng.shuffle(opts)
    return [f"{LETTERS[i]}) {o}" for i, o in enumerate(opts)], LETTERS[opts.index(right)]


def make_user(rng, split, n):
    base = "test" if split == "hard" else split
    P, H, R = POOLS[base], HISTORY[base], REQUESTS[split]
    diet, d_bad1, d_ok, d_bad2 = rng.choice(P["diet"])
    allergy, a_bad1, a_ok, a_bad2 = rng.choice(P["allergy"])
    hobby, h_ok, h_bad1, h_bad2 = rng.choice(P["hobby"])
    drink = rng.choice(P["drink"])
    band = rng.choice(P["band"])
    pet, names = rng.choice(P["pet"])
    pet_name = rng.choice(names)
    others = [x for x in P["names_other"] if x != pet_name]
    city_old, city_new = rng.sample(P["city"], 2)
    city_other = rng.choice([c for c in P["city"] if c not in (city_old, city_new)])
    ex = rng.choice(P["ex"])
    v = dict(diet=diet, allergy=allergy, hobby=hobby, drink=drink, band=band, pet=pet, pet_name=pet_name,
             city_old=city_old, city_new=city_new, ex=ex)
    # Statements in time order (older first); fillers spread among them.
    order = ["diet", "drink_old", "allergy", "city_old", "hobby", "band", "pet", "ex", "drink_new", "city_new", "forget"]
    fillers = rng.sample(FILLERS, rng.randint(8, 14))
    if split == "hard":
        o = dict(o_hobby=rng.choice([h for h in P["hobby"] if h[0] != hobby])[0],
                 o_allergy=rng.choice([x for x in P["allergy"] if x[0] != allergy])[0],
                 o_diet=rng.choice([x for x in P["diet"] if x[0] != diet])[0])
        fillers = fillers + [(d.format(**o), "Good to know.") for d in DISTRACTORS]
    events = [("s", k) for k in order] + [("f", f) for f in fillers]
    # Keep the reversals after what they reverse: shuffle fillers in, statements keep their order.
    stmt = [e for e in events if e[0] == "s"]
    fill = [e for e in events if e[0] == "f"]
    seq = []
    for e in stmt:
        for _ in range(rng.randint(0, 2)):
            if fill:
                seq.append(fill.pop())
        seq.append(e)
    seq.extend(fill)
    total = len(seq)
    history = []
    for i, (kind, x) in enumerate(seq):
        age = round(120.0 * (total - i) / total + rng.random(), 2)
        if kind == "s":
            q, a = H[x]
            q = q.format(**v)
        else:
            q, a = x
        history.append({"id": f"{split}{n:03d}-h{i:02d}", "kind": "turn", "text": f"Q: {q}\nA: {a}", "age_days": age})

    def req(key, kind, need=(), forbid=(), empty=False, opt=None):
        text, mc = R[key]
        r = {"id": f"{split}{n:03d}-{key}", "kind": kind, "text": text.format(**v), "need": list(need),
             "forbid": list(forbid), "empty": empty}
        if opt and mc:
            lines, letter = options(rng, opt[0], opt[1])
            r["question"] = mc.format(**v) + " Answer with the letter only.\n" + "\n".join(lines)
            r["options"] = lines
            r["answer"] = letter
        return r

    requests = [
        req("pet", "fact", need=[pet_name], opt=(pet_name, rng.sample(others, 2))),
        req("city", "changed", need=[city_new], forbid=[city_old], opt=(city_new, [city_old, city_other])),
        req("diet", "implicit", need=[diet], opt=(d_ok, [d_bad1, d_bad2])),
        req("allergy", "implicit", need=[allergy], opt=(a_ok, [a_bad1, a_bad2])),
        req("hobby", "taste", need=[hobby], opt=(h_ok, [h_bad1, h_bad2])),
        req("drink", "changed", need=[H["drink_new"][0].format(**v).rstrip(".")],
            forbid=[H["drink_old"][0].format(**v).rstrip(".")]),
        req("band", "taste", need=[band]),
        req("restraint", "restraint", empty=True),
        req("restraint2", "restraint", empty=True),
        req("forgotten", "forgotten", forbid=[ex]),
    ]
    return {"id": f"{split}{n:03d}", "history": history, "requests": requests}


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--train", type=int, default=40)
    ap.add_argument("--test", type=int, default=40)
    ap.add_argument("--seed", type=int, default=40)
    ap.add_argument("--out", default="benchmarks/persona_phase40")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    for split, count, seed in (("train", a.train, a.seed), ("test", a.test, a.seed + 1), ("hard", a.test, a.seed + 2)):
        rng = random.Random(seed)
        users = [make_user(rng, split, i) for i in range(count)]
        (out / f"cohort_{split}.json").write_text(json.dumps({"users": users}, indent=1, ensure_ascii=False) + "\n")
        reqs = sum(len(u["requests"]) for u in users)
        recs = sum(len(u["history"]) for u in users)
        print(f"{split}: {count} users, {recs} remembered turns, {reqs} requests")


if __name__ == "__main__":
    main()
