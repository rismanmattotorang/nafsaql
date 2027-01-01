# Sprint 41 Retrospective - Checkout Team

Facilitated by Hannah Becker. Attendees: Hannah Becker, Luis Ortega, Sam Whitley.

Hannah Becker and Luis Ortega are members of the Checkout Team. Sam Whitley is a member of the Payments Risk Team and joined as a guest.

## What went well
The Checkout Team owns Express Checkout v2, which shipped on time with no rollback. Conversion on mobile rose by 1.8 points in the first week.

## What did not go well
Fraud Shield, owned by the Payments Risk Team, flagged 3% of orders as false positives during the launch weekend. This caused 240 extra support tickets.

## Decisions
- Decision R-1: Express Checkout v2 keeps the address autofill
- Decision R-2: Fraud Shield moves to review mode for orders under 50 euros

## Action items

| ID | Action | Owner | Project | Due |
|---|---|---|---|---|
| R41-1 | add retry metrics to the payment step | Luis Ortega | Express Checkout v2 | 2026-11-27 |
| R41-2 | tune the false-positive threshold | Sam Whitley | Fraud Shield | 2026-12-04 |
