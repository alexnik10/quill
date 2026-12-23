# Shared media: paging and thumbnails while scrolling

Issue 1689. Telegram Desktop's `Info::Media` list is the model.

**Older pages.** The next page is asked for while two screens are still
unread (`ListWidget::checkMoveToOtherViewer`, `kPreloadIfLessThanScreens`).
There is no button. A failed page ends the list in its error and Retry, and
is not asked again by itself.

**Pictures.** Only the items on screen and one screen around ask for a
thumbnail (`ListWidget::clearHeavyItems`), and only the small size: a photo's
`m`, a video's or GIF's thumbnail, a document's thumbnail, a track's cover, a
link preview's photo. Ones that leave that range are cancelled, and so are all
of them when the gallery closes (`SharedMediaState::asked_thumbs`). As in
`PhotoData::load` and `DocumentData::loadThumbnail`, the automatic media
download settings do not apply to thumbnails.

Both run from `ui/shared_media_upkeep.rs` once the panel is laid out and on
every wheel event. Only the main window draws the panel; a chat window hands
its group info to it.
