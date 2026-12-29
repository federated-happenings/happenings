# 60. Notifications by Web Push

- Status: accepted
- Date: 2026-12-29
- Extends: [ADR 0020](0020-app-and-shared-links.md)

## Context

Reminders reach people by mail, and many instances at home send none. Then somebody only learns that a concert is cancelled if they happen to open the app. Browsers can show notifications while the app is closed. The way there always leads through the push service of whoever makes the browser: Google, Apple, Mozilla or Microsoft.

## Decision

**Web Push, without an account at anybody's.** The instance draws a key pair on first use and signs with it (RFC 8292). Every message is sealed for one browser (RFC 8291). `output-push` does both with `ring`, which is here already, and is checked against the example in the standard.

**The service learns as little as it can.** It cannot read a message. It sees the address of the instance, which device a message is for, and when. Messages are filled up to one length, so that does not tell anything either. The page *Mitteilungen* and the privacy text say so in plain words.

**Off until a person switches it on, on each device.** They choose what about: sales, cancelled or moved events they want to go to, friends who go. Closing exhibitions and new dates of those they follow can be added.

**Who may see something may hear it, nobody else.** Friends and circles are asked in the same place as for the wall (ADR 0050, 0051, 0062), at the moment of sending. A yes is told ten minutes later at the earliest, so that it can be taken back or kept to oneself first, and no longer than a day. What was shown on a phone cannot be taken back.

**A device goes with its session.** Signing out, here or from another device, ends notifications there. So does somebody else signing in.

**Few.** From 9 to 21 o'clock; at night only a change to something in the next four hours. More than three at once become one. Everything is said once, and what a notification said is not mailed as well.

**A new date is remembered per person.** It takes the answers away, so the event does not show who wanted to go. `counted_on` keeps what somebody with a device last knew.

**Only known push services are called.** The browser names the address, so a member could name any. A list of hosts keeps this server from knocking elsewhere.

## Consequences

- It needs HTTPS. iPhones and iPads only do it for the app on the home screen.
- Browsers with a push service of their own are refused until it is on the list in `push.rs`.
- The private key is in the database. If it is lost, everybody has to switch notifications on again.
- A device that takes nothing for 14 days is forgotten.
