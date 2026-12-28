# Enforcing the local storage limits (#1736)

TDLib's optimizer runs at most once a day (`StorageManager::schedule_next_gc`,
source at `ba53e6ae`), and changing a limit does not start it. Telegram
Desktop's cache (`lib_storage`, `storage_cache_database_object.cpp`) checks
its limits when they change and after writes, and removes the least recently
used data soon after the total goes over. Quill now does the same, per
account (`storage_cleanup::Cleaner`, sent from the poll ticks).

## When

- 1 s after a limit changes, 5 s after the first look at a signed-in account.
- After downloads: 30 s after one finishes, `getStorageStatisticsFast` is
  asked (TDLib's running count; no folder scan). Over the limit, a run
  starts, at least 5 minutes after the last one. A download also brings a
  pending retry forward to the same spacing.
- Never with both limits off, before Ready, or while another storage request
  is out: TDLib cancels a running cleanup or scan for the next one.

A run is `getStorageStatistics`, `optimizeStorage`, then
`getStorageStatistics` again. The second read is needed because
`FileGcWorker` counts a file whose `unlink` failed as removed. What is left
is retried after 6 minutes, 30 minutes and 2 hours, then left until the next
download or limit change.

When the files that are kept (below) reach the size limit on their own, no
removal can get under it. One run then removes the rest, with no retries,
and there is no other until a limit changes or a later folder read finds that
the kept files fit again. This lasts for the session. "Clear files older than"
is then left to TDLib's daily run for that session, and the emptying run
happens again at each start of Quill.

## What may go

Stickers, profile photos and thumbnails count and may go: Telegram Desktop
keeps them in the same cache and prunes them with the rest, and TDLib
downloads them again when they are shown.

Kept, and counted against the limit: secret chat files and self-destructing
media (the server may not give them out again), chat backgrounds and
notification sounds (TDLib's own cleanup keeps them; they are used where
there is no time to fetch them). `size` is the limit less what these hold,
because `FileGcWorker` applies it to the eligible files only. A run that finds
the usage already under the limit applies the age rule alone, with no size.

Files in use are protected by cache folder, the finest TDLib offers for
files that have no chat: those of open players, the viewer,
Picture-in-Picture, the story shown, composer attachments and uploads. A held
folder waits for a later run, so usage can stay over the limit while, for
example, a track is loaded.

A file opened in another app, previewed, or shown in its folder is held until
Quill quits, because Quill cannot see when the other app lets go of it, and
removing a document being edited would lose the edits. The cost: that whole
folder (`documents`, `videos`, ...) is not cleaned by Quill until the next
start.

## Unfinished downloads

They are never removed by this cleanup, paused ones included, and do not
count against the limit, so the usage page can stay over it by their size.
Leaving `fileTypeUnknown` out of `file_types` is not enough: TDLib saves a
partial download in its database under its final type (`FileDownloader.cpp`)
and `FileStatsWorker` takes the type from there. So for the length of a
removal Quill sets the modification time of the files in the two `temp`
folders to now, which `immunity_delay` then covers, and sets it back after.
TDLib does not check a partial file's time
(`check_partial_local_location`). TDLib's daily cleanup still removes old
partial files.

`immunity_delay` is 5 minutes (TDLib's default is an hour): long enough to
open or save a finished download, short enough that lowering the limit frees
what was fetched today. Files outside the TDLib folders are never scanned.

## What people will notice

Accounts that never chose a limit were given 1 GiB and 31 days by
`maybe_seed_storage_limits`, so enforcing limits affects most accounts.
TDLib also takes a removed file off its Downloads list
(`FileManager::on_file_unlink`), which now happens sooner.

## "No limit"

`storage_max_files_size` takes at most `i32::MAX`. The old `1 << 40` was
refused, so such an account kept its earlier size limit. It reads back as
that limit, and is now enforced, until "No limit" is chosen again.

TDLib's daily optimizer is unchanged.
