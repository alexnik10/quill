//! Applies TDLib updates and answers for stickers, custom emoji, emoji statuses, reactions, GIFs and the media library.
use crate::state::*;
use crate::telegram::envelope::StickersPayload;

impl Session {
    /// Applies one stickers payload; called by
    /// [`Session::apply_payload`].
    pub(crate) fn apply_stickers_payload(
        &mut self,
        payload: StickersPayload,
        pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        // An answer ends its list's fetch, when it is the request the list
        // waits for; an update carries no request.
        // The list's data is written only by that request: an older answer
        // (the list was refetched, cancelled or marked out of date since it
        // was asked) is dropped with its fetch.
        let current = pending
            .and_then(|pending| {
                self.stickers
                    .stickers
                    .lists
                    .for_purpose(pending.purpose)
                    .map(|list| list.answered(Some(pending.id), ()))
            })
            .unwrap_or(true);
        match payload {
            StickersPayload::UpdateActiveEmojiReactions { emojis } => {
                self.stickers.active_reactions = emojis;
                self.stickers.reaction_art.retry_failed();
                self.stickers
                    .message_reaction_options
                    .mark_stale(|_, _| true);
            }
            StickersPayload::StickerSets { sets, .. } => {
                for set in &sets {
                    self.remember_files(&set.cover_files);
                }
                if matches!(
                    pending.map(|p| p.purpose),
                    Some(RequestPurpose::Stickers(
                        StickersPurpose::GetAttachedStickerSets { .. }
                    ))
                ) {
                    // B11: "Attached Stickers" of a photo or video, for the
                    // request the box waits for.
                    if let Some(request) = pending.map(|p| p.id)
                        && self.stickers.stickers.attached.waits_for(Some(request))
                    {
                        self.stickers.stickers.attached = AttachedSets::Answered {
                            request,
                            first: sets.first().map(|set| set.id),
                        };
                    }
                } else if pending.map(|p| p.purpose)
                    == Some(RequestPurpose::GetInstalledStickerSets)
                {
                    if current {
                        self.accept_installed_sticker_sets(sets);
                    }
                } else if pending.map(|p| p.purpose) == Some(RequestPurpose::GetArchivedStickerSets)
                {
                    if current {
                        self.accept_archived_sticker_sets(sets);
                    }
                } else if pending.map(|p| p.purpose) == Some(RequestPurpose::SearchStickerSets) {
                    // Slice S8: `searchStickerSets` answers with `stickerSets`.
                    if current {
                        self.accept_found_sticker_sets(sets);
                    }
                } else if pending.map(|p| p.purpose)
                    == Some(StickersPurpose::GetInstalledMaskSets.into())
                {
                    self.accept_installed_mask_sets(pending.map(|p| p.id), sets);
                } else if let Some(RequestPurpose::Stickers(
                    StickersPurpose::GetArchivedMaskSets { first_page },
                )) = pending.map(|p| p.purpose)
                {
                    self.accept_archived_mask_sets(pending.map(|p| p.id), sets, first_page);
                } else if pending.map(|p| p.purpose) == Some(RequestPurpose::GetInstalledEmojiSets)
                {
                    // Slice S10: emoji `stickerSets` land in the emoji panel (see emoji.rs).
                    self.accept_installed_emoji_sets(pending.map(|p| p.id), sets);
                } else if pending.map(|p| p.purpose) == Some(RequestPurpose::SearchEmojiSets) {
                    self.accept_found_emoji_sets(pending.map(|p| p.id), sets);
                }
            }
            // Slice S15: `updateInstalledStickerSets` — TDLib's authoritative
            // new order after a usage-driven (sticker send with
            // `update_order_of_installed_sticker_sets`) or manual reorder.
            // Applied in place so an open panel reshuffles live; an empty
            // cache is a no-op and the next fetch arrives ordered.
            StickersPayload::UpdateInstalledStickerSets {
                sticker_set_ids,
                is_regular,
                is_mask,
            } => {
                if is_mask {
                    self.apply_mask_order(&sticker_set_ids);
                } else {
                    self.apply_installed_sticker_set_order(&sticker_set_ids, is_regular);
                }
            }
            // B11: other devices changed recents, favorites, trending or the
            // reaction lists; mark the loaded caches stale (the driver
            // refetches) or store the pushed value.
            StickersPayload::UpdateRecentStickers { is_attached } => {
                if !is_attached {
                    self.stickers.stickers.lists.recent.outdate();
                }
            }
            StickersPayload::UpdateFavoriteStickers => {
                self.stickers.stickers.lists.favorites.outdate()
            }
            StickersPayload::UpdateTrendingStickerSets { is_regular } => {
                if is_regular {
                    self.stickers.stickers.lists.trending.outdate();
                } else {
                    // The shown tab asks again; any other is asked when
                    // it is selected.
                    let emoji = &mut self.stickers.emoji;
                    if emoji.open && emoji.tab == crate::emoji::EmojiSetTab::Trending {
                        emoji.lists.trending.outdate();
                    }
                }
            }
            payload @ (StickersPayload::MessageEffect { .. }
            | StickersPayload::AvailableMessageEffects { .. }) => {
                self.apply_message_effect_payload(payload);
            }
            payload @ (StickersPayload::EmojiEffectSticker { .. }
            | StickersPayload::AnimatedEmojiMessageClicked { .. }) => {
                self.apply_emoji_effect_payload(payload, pending);
            }
            StickersPayload::EmojiReaction { stickers, files } => {
                self.remember_files(&files);
                self.stickers
                    .reaction_art
                    .answered(pending.map(|p| p.id), *stickers);
            }
            StickersPayload::UpdateDefaultReactionType { reaction_type } => {
                self.stickers.default_reaction = ReactionChoice::from_type(&reaction_type);
            }
            // Slice S8: `getTrendingStickerSets` answers with
            // `trendingStickerSets`.
            StickersPayload::TrendingStickerSets {
                sets,
                is_premium,
                total_count,
            } => {
                for set in &sets {
                    self.remember_files(&set.cover_files);
                }
                if pending.map(|p| p.purpose) == Some(RequestPurpose::GetTrendingStickerSets) {
                    if current {
                        self.accept_trending_sticker_sets(
                            pending.map(|p| p.id),
                            sets,
                            is_premium,
                            total_count.max(0) as usize,
                        );
                    }
                } else if pending.map(|p| p.purpose) == Some(RequestPurpose::GetTrendingEmojiSets) {
                    // Slice S10: emoji `trendingStickerSets` land in the emoji panel (see emoji.rs).
                    self.accept_trending_emoji_sets(
                        pending.map(|p| p.id),
                        sets,
                        total_count,
                        is_premium,
                    );
                }
            }
            // Slice S8: `searchStickers` / `getFavoriteStickers` /
            // `getRecentStickers` answer with bare `stickers`.
            StickersPayload::Stickers { stickers, files } => {
                self.remember_files(&files);
                let purpose = pending.map(|p| p.purpose);
                if purpose == Some(RequestPurpose::SearchStickers) {
                    if current {
                        self.accept_found_stickers(stickers);
                    }
                } else if purpose == Some(RequestPurpose::SuggestStickers) {
                    // Slice S12: composer suggestions land in their own
                    // slot — never the search UI's `found_stickers`. Only the
                    // request the composer waits for lands.
                    if self
                        .stickers
                        .stickers
                        .suggest_for
                        .waits_for(pending.map(|p| p.id))
                    {
                        self.accept_sticker_suggestions(stickers);
                    }
                } else if purpose == Some(RequestPurpose::GetReactionAnimations) {
                    self.stickers
                        .reaction_art
                        .generic_answered(pending.map(|p| p.id), Some(stickers));
                } else if purpose == Some(RequestPurpose::GetFavoriteStickers) {
                    if current {
                        self.accept_favorite_stickers(stickers);
                    }
                } else if purpose == Some(RequestPurpose::GetRecentStickers) {
                    if current {
                        self.accept_recent_stickers(stickers);
                    }
                } else if purpose == Some(RequestPurpose::GetPremiumStickerExamples) {
                    self.payments
                        .hub
                        .premium_stickers
                        .answered(pending.map(|p| p.id), stickers);
                } else if purpose == Some(RequestPurpose::GetGreetingStickers) {
                    self.stickers
                        .stickers
                        .greeting
                        .answered(pending.map(|p| p.id), stickers);
                } else if purpose == Some(RequestPurpose::GetCustomEmojiStickers) {
                    // Slice S10: bare `stickers` land in the emoji panel (see emoji.rs).
                    self.accept_custom_emoji_stickers(stickers);
                    if let Some(pending) = pending {
                        self.stickers.emoji.custom_emoji_lookup_answered(pending.id);
                    }
                    // A mini app's suggested-emoji lookup waits on this
                    // answer: it finds it in the cache on its next pass.
                    crate::wake::MINI_APPS.poke();
                } else if purpose == Some(RequestPurpose::GetForumTopicDefaultIcons) {
                    self.accept_topic_default_icons(pending.map(|p| p.id), stickers);
                } else if purpose == Some(RequestPurpose::GetBackgroundEmojiIcons) {
                    self.accept_background_emoji_icons(pending.map(|p| p.id), stickers);
                } else if purpose == Some(RequestPurpose::GetProfilePhotoEmojiIcons) {
                    self.accept_profile_photo_emoji_icons(pending.map(|p| p.id), stickers);
                } else if purpose == Some(RequestPurpose::GetChatPhotoEmojiIcons) {
                    self.accept_chat_photo_emoji_icons(pending.map(|p| p.id), stickers);
                } else if purpose == Some(RequestPurpose::GetStoryCustomEmojiStickers) {
                    // Phase 9.2+: story reaction picker visuals — keyed by
                    // sticker id (= custom emoji id).
                    self.accept_story_custom_emoji_stickers(pending.map(|p| p.id), stickers);
                } else if purpose
                    == Some(RequestPurpose::Stories(StoriesPurpose::Live(
                        LiveStoryPurpose::GetBursts,
                    )))
                {
                    self.set_live_bursts(stickers, pending.map(|p| p.id));
                }
            }
            StickersPayload::EmojiKeywords { keywords } => {
                if let Some(pending) = pending.filter(|p| p.purpose == RequestPurpose::SearchEmojis)
                {
                    self.stickers
                        .emoji
                        .keyword_lookups
                        .answered(pending.id, keywords);
                }
            }
            // Slice S10: emoji payloads — purpose-gated dispatch lives in emoji.rs.
            payload @ (StickersPayload::EmojiStatuses { .. }
            | StickersPayload::EmojiStatusCustomEmojis { .. }
            | StickersPayload::AnimatedEmoji { .. }
            | StickersPayload::Emojis { .. }
            | StickersPayload::EmojiCategories { .. }) => {
                self.dispatch_emoji_payload(
                    pending.map(|p| p.purpose),
                    pending.map(|p| p.id),
                    payload.into(),
                );
            }
            // A set changed: the lists that show it are refetched by their
            // own marks; nothing is kept per set.
            StickersPayload::UpdateStickerSet { .. } => {}
            StickersPayload::StickerSet {
                id,
                stickers,
                files,
                title,
                name,
                is_installed,
                is_owned,
                is_custom_emoji,
                emojis,
            } => {
                if pending.map(|p| p.purpose) == Some(RequestPurpose::EmojiAnimations) {
                    self.remember_files(&files);
                    self.accept_emoji_animations(&stickers, &emojis);
                } else if let Some(request) = pending
                    .filter(|p| p.purpose == RequestPurpose::Chats(ChatsPurpose::DeepLinkResolve))
                    .map(|p| p.id)
                    && matches!(
                        self.chats_state.deep_link_stage(),
                        Some(DeepLinkState::ResolvingChat {
                            action: DeepLinkAction::StickerSet { .. },
                            request: slot,
                        }) if *slot == request
                    )
                {
                    // `addstickers` / `addemoji` link: hand the set id to the
                    // preview dialog (`getStickerSet` loads its stickers).
                    self.chats_state.enter_deep_link_stage(DeepLinkState::Ui(
                        crate::deep_link_types::DeepLinkUi::StickerSet { set_id: id },
                    ));
                } else if let Some((
                    request,
                    RequestPurpose::Stickers(StickersPurpose::ViewStickerSet { set_id }),
                )) = pending.map(|p| (p.id, p.purpose))
                {
                    self.remember_files(&files);
                    self.accept_sticker_set_view(
                        request,
                        set_id,
                        StickerSetViewStage::Ready {
                            title,
                            name,
                            installed: is_installed,
                            is_emoji: is_custom_emoji,
                            is_owned,
                            stickers,
                        },
                    );
                } else if let Some(PendingRequest {
                    id,
                    purpose:
                        RequestPurpose::Stickers(StickersPurpose::CustomEmojiPack { emoji_id, set_id }),
                    ..
                }) = pending
                {
                    self.accept_custom_emoji_preview(*id, *emoji_id, *set_id, title);
                } else if let Some(RequestPurpose::Stickers(StickersPurpose::EmojiPackTitle {
                    set_id,
                })) = pending.map(|p| p.purpose)
                {
                    // Only the ask this title waits for lands; a pack with
                    // no title is asked again by the next menu.
                    let titles = &mut self.stickers.emoji_pack_titles;
                    if matches!(titles.get(&set_id), Some(PackTitle::Asking(asked)) if Some(*asked) == pending.map(|p| p.id))
                    {
                        if title.is_empty() {
                            titles.remove(&set_id);
                        } else {
                            titles.insert(set_id, PackTitle::Known(title));
                        }
                    }
                } else if let Some(RequestPurpose::Stickers(StickersPurpose::GetMaskSet {
                    set_id,
                })) = pending.map(|p| p.purpose)
                {
                    self.remember_files(&files);
                    self.accept_mask_set(pending.map(|p| p.id), set_id, stickers);
                } else if let Some(RequestPurpose::Stickers(StickersPurpose::LoadLibrarySet {
                    set_id,
                })) = pending.map(|p| p.purpose)
                {
                    self.remember_files(&files);
                    self.accept_library_set(set_id, stickers);
                } else if pending.map(|p| p.purpose) == Some(RequestPurpose::GetStickerSet) {
                    self.remember_files(&files);
                    self.accept_sticker_set(pending.map(|p| p.id), id, stickers);
                }
            }
            StickersPayload::Animations { animations, files } => {
                if pending.map(|p| p.purpose) == Some(RequestPurpose::GetSavedAnimations) {
                    self.remember_files(&files);
                    self.accept_saved_animations(pending.map(|p| p.id), animations);
                }
            }
            StickersPayload::UpdateSavedAnimations { .. } => {
                self.stickers.gifs.saved_outdated();
            }
            // Slice S9: `updateAnimationSearchParameters` (schema 1.8.67,
            // line 11064) — server-pushed; store the provider name and the
            // new suggested search emojis for the GIF search surface.
            StickersPayload::UpdateAnimationSearchParameters { provider, emojis } => {
                self.stickers.gifs.search_provider = provider;
                self.stickers.gifs.provider_emojis = emojis;
            }
        }
    }
}
