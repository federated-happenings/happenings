# 14. Profiles by link instead of accounts

- Status: accepted
- Date: 2026-12-26

## Context

An instance belongs to one person, but testing needs several, and households share one. Answers, follows and settings must not mix. The plan promises "no accounts".

## Decision

Everything personal hangs on a profile. The owner's profile opens with `HAPPENINGS_ADMIN_TOKEN`; other people get a personal link (`/p/<secret>`) that sets a cookie. There are no passwords, names are labels, and the owner can remove a profile with everything in it. Without an admin token, everyone who reaches the instance is the owner.

World facts (venues, events, observations) are shared by all profiles. Only the owner changes venues.

## Consequences

Test people start with one tap. Whoever has the link is that person, so links must be sent privately. If real sign-in is needed later, it can hand out the same cookie.
