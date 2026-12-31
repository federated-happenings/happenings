# 73. Nothing on is no error

- Status: accepted
- Date: 2026-12-31
- Extends: [ADR 0019](0019-agents-come-last-and-are-checked.md)

## Context

If the model saw no event on a page, that was an error: "maybe nothing is planned, maybe it needs a browser". Everybody who looks after venues had it on the wall, one line per venue. Of five such lines, one venue was in hibernation until February and said so, one had only old dates, and three had a full programme that we did not see. The other way round, a page that listed twenty events yesterday and none today was no error at all.

## Decision

**The website has to say it.** With the same question the model also answers why nothing is on: a sentence, copied, and a date. We keep it only if the sentence is printed word for word, and the date only if it stands in it or next to it. From the words we tell, without the model, which of three it is:

- a break, with the day it goes on if there is one
- nothing planned
- only events that are over, the latest at most a year and a half ago

Opening hours and closing days are none of these. Old dates prove nothing if the site links to a programme on which we saw nothing: then the programme most likely needs a browser.

Whoever opens the venue reads the reason with its quote. On the day the break ends the model is asked again, even if the page has not changed.

**Without a word it is an error.** So it is when nothing was ever seen, and new: when at least two upcoming events were known and none is left on the page. Only a break explains that. The events stay, as before.

**The wall tells admins, in one line.** Who can do something about it finds the details under "Links" and "Jobs". That the model is away or used up is not about a venue and is not counted. Members do not see on venues that they cannot be read.

## Consequences

The answer of the model has one more field, but there is no additional question. The migration asks once more about pages on which nothing was seen, because they are otherwise read again only when they change.

A break is recognised by German and some English words. In other languages it stays an error, as before. Organisers without a place of their own are not checked for vanished events, and artists on tour are not asked why there are no dates.
