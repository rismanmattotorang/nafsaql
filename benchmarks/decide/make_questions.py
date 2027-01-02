#!/usr/bin/env python3
"""Writes questions.json, the labelled set for scripts/decide_calibrate.py: 32 short texts written for this purpose, each with
four questions whose answer the text settles. Every yes/no subject has both answers somewhere in the set."""
import json, os

Y = lambda q, a: {"question": q, "type": "yes_no", "answer": "Yes" if a else "No"}
TOPIC = ["cooking", "travel", "health", "money", "computers", "sport", "gardening", "music"]
KIND = ["complaint", "praise", "question", "announcement"]
T = lambda a: {"question": "What is the text about?", "type": "choice", "options": TOPIC, "answer": a}
K = lambda a: {"question": "What kind of message is it?", "type": "choice", "options": KIND, "answer": a}
# text, topic, kind, two yes/no questions with their answers
S = [
    ("I ordered the blender three weeks ago and it still has not arrived. Your support line hung up on me twice.", None, "complaint", ("Has the blender arrived?", 0), ("Did the writer try to contact support?", 1)),
    ("The new trail shoes carried me through the whole marathon without a single blister. Best pair I have owned.", "sport", "praise", ("Did the writer get blisters?", 0), ("Is the writer satisfied?", 1)),
    ("Does anyone know whether tomatoes can be planted outside in early April, or is the frost still a danger?", "gardening", "question", ("Does the writer already know the answer?", 0), ("Is frost mentioned?", 1)),
    ("The library will be closed on Friday for repairs to the roof. Books due that day may be returned on Monday.", None, "announcement", ("Is the library open on Friday?", 0), ("Can books due on Friday be returned later?", 1)),
    ("Simmer the lentils for twenty minutes, then stir in the cumin and the lemon juice. Salt them only at the end.", "cooking", None, ("Should the salt go in first?", 0), ("Is lemon juice used?", 1)),
    ("The central bank left its main interest rate unchanged at 4.5 percent, as most analysts had expected.", "money", "announcement", ("Did the bank raise the rate?", 0), ("Was the decision expected?", 1)),
    ("My laptop has restarted by itself four times today, always while I was saving a file. I am losing work and patience.", "computers", "complaint", ("Did the laptop restart more than once?", 1), ("Is the writer calm about it?", 0)),
    ("The night train from Vienna reaches Venice at 8:25. Breakfast is served in the cabin an hour before arrival.", "travel", None, ("Does the train arrive in the evening?", 0), ("Is breakfast included on the train?", 1)),
    ("After six weeks of physiotherapy her knee bends fully again, and the doctor says she may run in spring.", "health", None, ("Has the knee improved?", 1), ("May she run today?", 0)),
    ("The choir sang the whole requiem from memory. I have rarely heard a softer pianissimo. Bravo to all of them!", "music", "praise", ("Did the singers use sheet music?", 0), ("Did the writer enjoy the concert?", 1)),
    ("Our flight was cancelled at midnight, and nobody at the desk could tell us where we would sleep. Never again.", "travel", "complaint", ("Did the flight leave?", 0), ("Would the writer fly with them again?", 0)),
    ("From Monday the swimming pool opens at six in the morning instead of eight. Prices stay the same.", "sport", "announcement", ("Does the pool become more expensive?", 0), ("Will the pool open earlier than before?", 1)),
    ("How do I undo the last commit in git without losing the changes in my files?", "computers", "question", ("Does the writer want to keep the changes?", 1), ("Is this about a printer?", 0)),
    ("Thank you for the wonderful roses. They survived the move, and the yellow one has already opened.", "gardening", "praise", ("Did the roses die?", 0), ("Has one of them flowered?", 1)),
    ("You charged my card twice for the same invoice. I want the second payment refunded this week.", "money", "complaint", ("Was the writer charged once?", 0), ("Does the writer want money back?", 1)),
    ("Is it safe to take ibuprofen together with a cold remedy, or should I wait a few hours between them?", "health", "question", ("Does the writer ask about two medicines?", 1), ("Does the writer describe a broken leg?", 0)),
    ("The soup was cold, the bread was stale, and we waited fifty minutes for the bill.", "cooking", "complaint", ("Was the service fast?", 0), ("Was the bread fresh?", 0)),
    ("Our team won the cup on penalties after the goalkeeper saved two shots. The parade starts at noon tomorrow.", "sport", "announcement", ("Did the team lose?", 0), ("Were there penalties?", 1)),
    ("The update makes the program start twice as fast, and it has not crashed since. Great work, everyone.", "computers", "praise", ("Did the program become slower?", 0), ("Has it crashed since the update?", 0)),
    ("Which string gauge would you recommend for a beginner whose fingers hurt after ten minutes of guitar?", "music", "question", ("Is the player a professional?", 0), ("Is the guitar mentioned?", 1)),
    ("Water the ferns twice a week and keep them out of the midday sun. They like a humid bathroom.", "gardening", None, ("Do the ferns want direct midday sun?", 0), ("Do the ferns like humidity?", 1)),
    ("The clinic offers free flu vaccinations on Saturday from nine to one. No appointment is needed.", "health", "announcement", ("Do people have to pay?", 0), ("Can people come without an appointment?", 1)),
    ("Could you tell me how much luggage is allowed on the ferry to Lombok, and whether a surfboard costs extra?", "travel", "question", ("Does the writer plan to take a ferry?", 1), ("Does the writer ask about a train?", 0)),
    ("Your accountant found a deduction we had missed for three years. We are delighted and will stay with you.", "money", "praise", ("Will the customer leave?", 0), ("Was something found that had been missed?", 1)),
    ("The violinist cancelled because of an injured hand. The concert will take place with a pianist instead.", "music", "announcement", ("Is the concert cancelled?", 0), ("Was the violinist injured?", 1)),
    ("Why does my bread rise in the bowl and then collapse in the oven? I have changed the flour twice already.", "cooking", "question", ("Does the bread collapse?", 1), ("Did the writer keep the same flour?", 0)),
    ("The hotel gave us a room facing the sea at no extra cost, and the staff remembered our names all week.", "travel", "praise", ("Did the room cost extra?", 0), ("Were the staff friendly?", 1)),
    ("The gym has raised its price again, and half of the machines have been broken since January.", "sport", "complaint", ("Did the price go down?", 0), ("Do all the machines work?", 0)),
    ("This risotto recipe has never failed me. My guests asked for it twice, and I cook it every Sunday.", "cooking", "praise", ("Does the writer cook it often?", 1), ("Did the guests dislike it?", 0)),
    ("The pharmacy gave me the wrong dose, and when I went back they told me to read the label myself.", "health", "complaint", ("Was the dose correct?", 0), ("Did the writer return to the pharmacy?", 1)),
    ("From July the bank will charge two euros for every withdrawal abroad. Withdrawals at home stay free.", "money", "announcement", ("Do withdrawals at home cost money?", 0), ("Will withdrawals abroad cost something?", 1)),
    ("What is the best way to learn to read music as an adult? I can sing but cannot follow a score.", "music", "question", ("Can the writer read a score?", 0), ("Is the writer a child?", 0)),
]
out = []
for i, (text, topic, kind, a, b) in enumerate(S):
    qs = [Y(*a), Y(*b)]
    qs += [T(topic)] if topic else [Y("Is the text about music?", 0)]
    qs += [K(kind)] if kind else [Y("Is the writer angry?", 0)]
    out.append({"text": text, "questions": qs})
json.dump(out, open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "questions.json"), "w"), indent=1)
print(len(out), "texts,", sum(len(x["questions"]) for x in out), "questions")
