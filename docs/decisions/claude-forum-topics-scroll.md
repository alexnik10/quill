# The topic list scrolls, and loads all of a forum (#1751)

## Cause

The scroller around the topic list had one child, the list, which was
`flex_1().min_h_0()`: exactly as high as the scroller. GPUI takes a
scroller's content size from its direct children, so there was nothing to
scroll. The rows were squeezed and then ran out of the window.

`forum_topics_pane` is now the scroller itself, with the rows as its direct
children at their declared height. Both places that show it (the column and
the conversation pane) get the same element.

## Pages

`getForumTopics` answers at most 100 topics with `total_count` and three
next offsets. `ForumTopicsMap` keeps them with the list: `MoreTopics` is
`End`, `Ready`, `Loading` (holding its `RequestId`) or `Failed`. Every list of
a forum's topics ends with `forum_topics_tail`, which asks for the next page
as it nears the view and shows the spinner or Retry. A failed page is asked
for again only by Retry.

TDLib names the last topic's offsets on the last page too, so only an empty
page ends the list. Once it has, the header counts the topics held; until
then it shows the approximate `total_count`, never less than the number held.

An opened topic that no page holds yet is listed after the held ones. Pages
then land above it, and it is brought back into view until the reader
scrolls.

## A change keeps the list on screen

A confirmed create, rename, close, pin or delete used to drop the list, which
showed "Loading" and lost the reader's place. It now outdates it. The refetch
is one first page. When that page has as many topics as `total_count`, it
replaces the list. Otherwise topics older than all of it stay, with their
cursor.

Left out: in a forum larger than one page, a topic deleted by someone else,
older than the whole first page, stays listed until the list is dropped.
TDLib sends no update for a deletion.

## Other scrollers

Fixed-height rows in a scrolling column shrink when the column overflows
unless they are `flex_none`. Saved Messages by chat drew its 64px rows 47px
high. It and the send-as, location, story post-as and group call rows are now
`flex_none`.
