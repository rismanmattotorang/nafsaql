# Decision 037: what counts as a domain in the G0 baseline

Date 2027-01-02. Status: **proposed**; the owner approved the run plan that contains it. Plan:
[`gate_run_plan.md`](../release/gate_run_plan.md). Requirement: ER-001, at least 4,600 tasks across at least five domains.

**Reading.** A domain is a subject area: mathematics, code, structured data, science and general knowledge. The product has its
own six kinds of request (code, math, structured, factual, open, other); two of them have no exact check, so they cannot
carry an accuracy baseline, and science and general knowledge are both `factual` to it.

**Questions.** `scripts/build_g0_sets.py` makes 3,300 questions from fixed seeds; with `core_set` from G2 each system answers more
than 4,600. Science and general knowledge come from MMLU-Pro with the options numbered, because the exact check compares
numbers.

**One attempt.** The product does not see the check of structured, science and general questions. Otherwise the careful mode would
try again after a failed check and could find an option by elimination, or read the expected value in the message. Maths and code keep
the check, as in G2, because checking the answer and trying again is how the product works there. The five areas are therefore
reported separately, never only as one average.

**Limits.** The structured questions are made from ten templates with one right value each. They test following instructions and
simple operations, not the variety of real schemas. MMLU-Pro is public, so the models may have seen some of it.
