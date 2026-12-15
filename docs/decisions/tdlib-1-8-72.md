# TDLib 1.8.72

Pin moved from `d18edaa2992e9caf2968d44b5fb8bec52ebd1e66` (1.8.71) to
`ba53e6aefe05047ca11c476bfad519c5d580e7d5` (1.8.72, layer 236). This is the
foundation dependency bump (`Part of #1605`); new 1.8.72 features (Newsfeed,
Bot Profile Widgets, Communities admin/ban management, spam and hidden-channel
toggles) will land in follow-up PRs.

## What changed in the pin

- `src/pins.rs`: `TDLIB_GIT_COMMIT` `ba53e6aefe05047ca11c476bfad519c5d580e7d5`,
  `TDLIB_CMAKE_VERSION` `1.8.72`, `TD_API_TL_SHA256`
  `c162f299…7c4d00a6d`, `TD_API_TL_BYTES` 1,277,558 to 1,301,111,
  `TD_API_TL_UPSTREAM_URL`.
- `schema/td_api.tl` re-vendored with `scripts/vendor-td-schema.sh`;
  `schema/README.md`, `docs/build.md`, `THIRD_PARTY.md`, `ROADMAP.md`, and
  `src/agent/guide.md` updated.
- `native/patches/tdlib-quill-takeout-contacts.patch`: applied cleanly with
  line-offset shifts against `ba53e6aef` and regenerated from `git diff` so
  all hunks apply at zero offset.

Schema diff (constructors, by name): **58 added, 0 removed, 6 changed**.

## Changed signatures

| Constructor | Change | Quill |
|---|---|---|
| `searchGiftsForResale` | `gift_id:int64` → `gift_ids:vector<int64>`, `+query:string`, `+reverse_order:Bool` | Updated `src/telegram/requests/gift_market.rs` to emit `"gift_ids": [gift_id.to_string()]`, `"query": ""`, `"reverse_order": false`, and dropped the removed `gift_id` field. Multi-gift search/query/reverse UI is deferred to a follow-up PR. |
| `sendMessageViewMetrics` | `+source:MessageSource`, `+recommendation:newsfeedRecommendation` | Quill does not call `sendMessageViewMetrics`. |
| `botInfo` | `+profile_widget:botProfileWidget` | Parsed permissively as JSON; Bot Profile Widgets are deferred to a follow-up PR. |
| `chat` | `+is_marked_as_spam:Bool` | Parsed permissively as JSON; spam toggle is deferred to a follow-up PR. |
| `gift` | `+is_new:Bool` | Parsed permissively as JSON; new-gift badge is deferred to a follow-up PR. |
| `supergroup` | `+is_hidden_from_chat_lists:Bool` | Parsed permissively as JSON; hidden-channel toggle is deferred to a follow-up PR. |

## Behavioral & nullability compatibility

- **Suggested posts (`suggestedPostPriceGram` removed on input)**: TDLib 1.8.72
  rejects `suggestedPostPriceGram` in `inputSuggestedPostInfo.price` with 400
  and cleared the `suggested_post_gram_cent_count_min` /
  `suggested_post_gram_cent_count_max` options. Quill keeps parsing and
  displaying historical incoming Gram-priced `suggestedPostInfo` messages
  (including `suggested_post_gram_earnings_per_mille` and balance shortfall
  checks), but removes the Grams currency tab from the suggest-price box,
  removes the dead min/max option hooks, prevents `SuggestTerms::to_input_json`
  from emitting `suggestedPostPriceGram`, and rejects Gram offers in
  `ConnectDriver::add_offer` and `send_suggested_change`.
- **Nullability**: verified and tested null handling for
  `authorizationStateWaitRegistration.terms_of_service`,
  `updateMessageFactCheck.fact_check`, and
  `updateMessageSuggestedPostInfo.suggested_post_info` (which clears
  `message.extras.suggested_post` on a loaded message).
- **Agent policy**: new TON wallet staking methods (`getTonWalletStakingInfo`,
  `getTonWalletStakeTransaction`, `getTonWalletUnstakeTransaction`) are
  automatically blocked by the existing `"TonWallet"` rule and covered by unit
  tests.

## How verified

- Patched TDLib built locally on macOS arm64 (`TDLIB_BUILD_TARGET="tdjson tdjson_static" bash scripts/build-tdlib.sh` under `heavy-gate`): `libtdjson.1.8.72.dylib` (SHA-256 `801732b9…b6f1e6`).
- Offline `ctypes` probe against the built `libtdjson.dylib`: `getOption("version")` = `1.8.72`, `commit_hash` = `ba53e6aefe05047ca11c476bfad519c5d580e7d5`; `getQuillSavedContacts`, `getQuillTakeoutMessageRanges`, `searchGiftsForResale` (new 1.8.72 signature), and `getNewsfeed` all parse cleanly.
- Full local gate (`bash /Users/idan/Developer/Projects/quill-tools/gate.sh`) and every `AGENTS.md` check script (`check-implicit-state.py`, `check-stage-enums.py`, `check-request-match.py`, `check-owned-timers.py`, `check-refcell-borrows.py`, `check-screen-state.py`, `check-window-scope.py`, `check-layout-style.py`, `check-file-size.sh`, `check-hotspots.sh`).
