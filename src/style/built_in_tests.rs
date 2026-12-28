//! Classic and Floating stay what they were: the numbers below are the
//! constants of `layout_style.rs` and `density.rs` before style files
//! existed, written down by hand. Do not take them from the table.

use super::*;

struct Before {
    look: Look,
    density: Density,
    control: ControlSize,
    icon_button: f32,
    title_bar: f32,
    sidebar_inset: f32,
    sidebar_gap: f32,
    tab_padding: f32,
    row_base: f32,
    row_line: f32,
    row_tags: f32,
    avatar: f32,
    /// The archive, community and topic rows kept Quill's photo and row
    /// size in Floating.
    own_scale_row: f32,
    own_scale_avatar: f32,
    row_inset: f32,
    row_gap: f32,
    row_lines_gap: f32,
    line_height: Option<f32>,
    header_inset: (f32, f32),
    pinned_inset_y: f32,
    pinned_lines: f32,
    pinned_line_height: Option<f32>,
    pinned_bar: f32,
    composer_inset_y: f32,
    composer_gap: f32,
    composer_field_min_h: Option<f32>,
    channel_bar: f32,
    message_gap: f32,
    sender_gap: f32,
    search_field: f32,
    search_photo: f32,
    search_inset_y: f32,
    search_gap: f32,
    top_photo: f32,
    gutter: f32,
    bar_gap: f32,
    radius: f32,
    open_row: OpenFill,
    search_corner: Corner,
}

const CLASSIC_STANDARD: Before = Before {
    look: Look::Lines,
    density: Density::Standard,
    control: ControlSize::Medium,
    icon_button: 32.,
    title_bar: 34.,
    sidebar_inset: 12.,
    sidebar_gap: 8.,
    tab_padding: 34.,
    row_base: 64.,
    row_line: 16.,
    row_tags: 24.,
    avatar: 46.,
    own_scale_row: 64.,
    own_scale_avatar: 46.,
    row_inset: 8.,
    row_gap: 12.,
    row_lines_gap: 2.,
    line_height: None,
    header_inset: (16., 8.),
    pinned_inset_y: 6.,
    pinned_lines: 34.,
    pinned_line_height: None,
    pinned_bar: 48.,
    composer_inset_y: 12.,
    composer_gap: 8.,
    composer_field_min_h: None,
    channel_bar: 52.,
    message_gap: 4.,
    sender_gap: 8.,
    search_field: 40.,
    search_photo: 40.,
    search_inset_y: 6.,
    search_gap: 4.,
    top_photo: 46.,
    gutter: 0.,
    bar_gap: 0.,
    radius: 0.,
    open_row: OpenFill::Tint,
    search_corner: Corner::Auto,
};

const CLASSIC_COMPACT: Before = Before {
    look: Look::Lines,
    density: Density::Compact,
    control: ControlSize::Small,
    icon_button: 24.,
    title_bar: 26.,
    sidebar_inset: 8.,
    sidebar_gap: 4.,
    tab_padding: 30.,
    row_base: 40.,
    row_line: 20.,
    row_tags: 24.,
    avatar: 32.,
    own_scale_row: 40.,
    own_scale_avatar: 32.,
    row_inset: 4.,
    row_gap: 8.,
    row_lines_gap: 0.,
    line_height: Some(18.),
    header_inset: (12., 4.),
    pinned_inset_y: 2.,
    pinned_lines: 32.,
    pinned_line_height: Some(16.),
    pinned_bar: 37.,
    composer_inset_y: 4.,
    composer_gap: 4.,
    composer_field_min_h: Some(32.),
    channel_bar: 36.,
    message_gap: 0.,
    sender_gap: 4.,
    search_field: 24.,
    search_photo: 32.,
    search_inset_y: 2.,
    search_gap: 0.,
    top_photo: 32.,
    gutter: 0.,
    bar_gap: 0.,
    radius: 0.,
    open_row: OpenFill::Tint,
    search_corner: Corner::Auto,
};

const FLOATING_STANDARD: Before = Before {
    look: Look::Cards,
    row_base: 72.,
    avatar: 54.,
    search_field: 44.,
    gutter: 16.,
    bar_gap: 8.,
    radius: 4.,
    open_row: OpenFill::Solid,
    search_corner: Corner::Round,
    ..CLASSIC_STANDARD
};

const FLOATING_COMPACT: Before = Before {
    look: Look::Cards,
    gutter: 16.,
    bar_gap: 8.,
    radius: 4.,
    open_row: OpenFill::Solid,
    search_corner: Corner::Round,
    ..CLASSIC_COMPACT
};

#[test]
fn classic_and_floating_keep_every_value_they_had() {
    for was in [
        CLASSIC_STANDARD,
        CLASSIC_COMPACT,
        FLOATING_STANDARD,
        FLOATING_COMPACT,
    ] {
        let at = Situation::of(was.look, was.density);
        // Every field by name: a new token does not compile here until it
        // says what it was before.
        let Shape {
            at: made_for,
            scale,
            controls,
            title_bar_height,
            sidebar_side_padding,
            sidebar_vertical_padding,
            sidebar_gap,
            chat_list_side_padding,
            chat_row_height,
            chat_row_extra_line,
            chat_row_tags,
            chat_row_photo,
            chat_row_side_padding,
            chat_row_gap,
            chat_row_text_gap,
            chat_row_line_height,
            chat_row_corner,
            chat_row_open_fill,
            chat_row_lines,
            chat_row_name_top: _,
            chat_row_preview_top: _,
            chat_row_name_size,
            chat_row_name_weight,
            chat_row_preview_size,
            chat_row_preview_weight,
            chat_row_time_size,
            chat_row_time_weight,
            chat_row_counter_height,
            chat_row_counter_side_padding,
            chat_row_counter_size,
            chat_row_counter_weight,
            chat_row_online_size,
            chat_row_call_size,
            chat_row_mention_size,
            archive_row_photo,
            topic_row_height,
            topic_row_photo,
            header_side_padding,
            header_vertical_padding,
            header_line_height,
            header_height,
            header_name_size,
            header_name_weight,
            header_status_size,
            header_button_width,
            header_button_press,
            header_button_corner,
            header_gap,
            pinned_bar_label_size,
            pinned_bar_label_weight,
            pinned_bar_preview_size,
            pinned_bar_button_press,
            pinned_bar_button_corner,
            folder_rail_width,
            folder_rail_icons_width,
            folder_rail_item_height,
            folder_rail_item_size,
            folder_rail_item_weight,
            folder_rail_mark,
            folder_rail_counter_ring,
            folder_tabs_height,
            folder_tabs_size,
            folder_tabs_weight,
            folder_tabs_mark,
            folder_tabs_mark_width,
            folder_tabs_mark_height,
            folder_tabs_mark_corner,
            folder_counter_height,
            folder_counter_side_padding,
            folder_counter_size,
            folder_counter_weight,
            composer_side_padding,
            composer_button_width,
            composer_button_press,
            composer_button_corner,
            composer_emoji_place,
            composer_format_button,
            composer_send_shape,
            composer_bar_height,
            bottom_bar_height,
            bottom_bar_action,
            pinned_bar_height: _,
            pinned_bar_stripe,
            pinned_bar_line_height,
            composer_height: _,
            composer_gap,
            channel_bar_height,
            message_gap,
            message_run_gap,
            message_vertical_padding,
            message_side_margin,
            message_text_size,
            message_line_height,
            message_name_size,
            message_name_weight,
            message_time_size,
            bubble_side_padding,
            bubble_vertical_padding,
            bubble_corner,
            bubble_small_corner,
            bubble_small_corners,
            bubble_tail,
            bubble_tail_width: _,
            bubble_tail_height: _,
            reply_line_width,
            reply_corner,
            reply_padding,
            reply_text_size,
            menu_corner,
            menu_side_padding,
            menu_vertical_padding,
            menu_row_height,
            menu_row_corner,
            menu_row_text_size,
            menu_row_icon_left,
            menu_row_text_left,
            menu_divider_gap,
            search_height,
            search_corner,
            search_fill,
            search_result_photo,
            search_result_vertical_padding,
            search_result_gap,
            frequent_contact_photo,
            card_margin,
            card_gap,
            card_corner,
            // The values from here on have their lines in `motion_tests` and
            // `controls_tests`.
            bubble_shadow: _,
            bubble_shadow_size: _,
            bubble_shadow_strength: _,
            menu_opening: _,
            font_family: _,
            icon_set: _,
            press_effect: _,
            motion_length: _,
            sidebar_bottom_padding: _,
            avatar_line: _,
            chat_row_name_emoji: _,
            chat_row_muted_bell: _,
            chat_row_label_color: _,
            chat_row_album: _,
            header_narrow_photo: _,
            pinned_bar_preview_color: _,
            pinned_bar_picture: _,
            message_time_color: _,
            message_checks_color: _,
            message_media_time: _,
            message_media_reactions: _,
            message_album_edge: _,
            message_code_fill: _,
            message_preview_fill: _,
            menu_new_window_line: _,
            button_corner: _,
            button_height: _,
            button_side_padding: _,
            button_text_size: _,
            button_text_weight: _,
            field_corner: _,
            field_height: _,
            field_side_padding: _,
            switch_width: _,
            switch_height: _,
            check_size: _,
            check_corner: _,
            radio_size: _,
            slider_track_height: _,
            slider_thumb_size: _,
            dialog_corner: _,
            dialog_padding: _,
            dialog_title_size: _,
            dialog_title_weight: _,
            dialog_buttons: _,
            tooltip_corner: _,
            tooltip_side_padding: _,
            tooltip_vertical_padding: _,
            tooltip_text_size: _,
            scrollbar_width: _,
            scrollbar_inset: _,
            scrollbar_corner: _,
            dropdown_corner: _,
            dropdown_padding: _,
            dropdown_row_height: _,
            dropdown_row_corner: _,
            dropdown_row_text_size: _,
        } = Shape::built_in(at);
        assert_eq!((made_for, scale), (at, None));
        assert_eq!(controls, was.control);
        assert_eq!(controls.icon_button(), was.icon_button);
        assert_eq!(controls.tab_padding(), was.tab_padding);
        assert_eq!(title_bar_height, was.title_bar);
        assert_eq!(sidebar_side_padding, was.sidebar_inset);
        assert_eq!(sidebar_vertical_padding, was.sidebar_inset);
        assert_eq!(sidebar_gap, was.sidebar_gap);
        assert_eq!(chat_list_side_padding, was.sidebar_inset);
        assert_eq!(chat_row_height, was.row_base);
        assert_eq!(chat_row_extra_line, was.row_line);
        assert_eq!(chat_row_tags, was.row_tags);
        assert_eq!(chat_row_photo, was.avatar);
        assert_eq!(chat_row_side_padding, was.row_inset);
        assert_eq!(chat_row_gap, was.row_gap);
        assert_eq!(chat_row_text_gap, was.row_lines_gap);
        assert_eq!(chat_row_line_height, was.line_height);
        // What the row's renderer had written into it, the same everywhere.
        assert_eq!(chat_row_corner, Corner::Auto);
        assert_eq!(chat_row_open_fill, was.open_row);
        assert_eq!(chat_row_lines, RowLines::Centred);
        assert_eq!((chat_row_name_size, chat_row_name_weight), (14., 600.));
        assert_eq!(
            (chat_row_preview_size, chat_row_preview_weight),
            (12., 400.)
        );
        assert_eq!((chat_row_time_size, chat_row_time_weight), (12., 400.));
        assert_eq!(chat_row_counter_height, 20.);
        assert_eq!(chat_row_counter_side_padding, 6.);
        assert_eq!(
            (chat_row_counter_size, chat_row_counter_weight),
            (12., 600.)
        );
        assert_eq!((chat_row_online_size, chat_row_call_size), (9., 14.));
        assert_eq!(chat_row_mention_size, 16.);
        assert_eq!(search_corner, was.search_corner);
        assert_eq!(search_fill, FieldFill::Outlined);
        assert_eq!(archive_row_photo, was.own_scale_avatar);
        assert_eq!(topic_row_height, was.own_scale_row);
        assert_eq!(topic_row_photo, was.own_scale_avatar);
        assert_eq!(
            (header_side_padding, header_vertical_padding),
            was.header_inset
        );
        assert_eq!(header_line_height, was.line_height);
        // What the bars and the folders had written into them.
        assert_eq!((header_height, header_gap), (None, 4.));
        assert_eq!((header_name_size, header_name_weight), (14., 600.));
        assert_eq!(header_status_size, 12.);
        assert_eq!((header_button_width, header_button_press), (32., 32.));
        assert_eq!(header_button_corner, Corner::Auto);
        assert_eq!(
            (pinned_bar_label_size, pinned_bar_label_weight),
            (12., 500.)
        );
        assert_eq!(
            (pinned_bar_preview_size, pinned_bar_button_press),
            (14., 24.)
        );
        assert_eq!(pinned_bar_button_corner, Corner::Auto);
        assert_eq!((folder_rail_width, folder_rail_icons_width), (68., 52.));
        assert_eq!(folder_rail_item_height, None);
        assert_eq!(
            (folder_rail_item_size, folder_rail_item_weight),
            (10., 400.)
        );
        assert_eq!(
            (folder_rail_mark, folder_rail_counter_ring),
            (RailMark::Bar, 0.)
        );
        assert_eq!(folder_tabs_height, None);
        assert_eq!((folder_tabs_size, folder_tabs_weight), (14., 400.));
        let mark = match was.look {
            Look::Lines => TabMarkShape::Line,
            Look::Cards => TabMarkShape::Pill,
        };
        assert_eq!(
            (folder_tabs_mark, folder_tabs_mark_width),
            (mark, MarkWidth::Tab)
        );
        assert_eq!(
            (folder_tabs_mark_height, folder_tabs_mark_corner),
            (2., Corner::Pixels(0.))
        );
        assert_eq!(
            (folder_counter_height, folder_counter_side_padding),
            (16., 4.)
        );
        assert_eq!((folder_counter_size, folder_counter_weight), (10., 600.));
        assert_eq!(composer_side_padding, 12.);
        assert_eq!((composer_button_width, composer_button_press), (32., 32.));
        assert_eq!(composer_button_corner, Corner::Auto);
        assert_eq!(composer_emoji_place, EmojiPlace::First);
        assert_eq!(composer_format_button, Shown::Shown);
        assert_eq!(composer_send_shape, SendShape::Circle);
        assert_eq!((composer_bar_height, bottom_bar_height), (None, None));
        assert_eq!(bottom_bar_action, BottomAction::Button);
        assert_eq!(pinned_bar_stripe, was.pinned_lines);
        assert_eq!(pinned_bar_line_height, was.pinned_line_height);
        assert_eq!(composer_gap, was.composer_gap);
        assert_eq!(channel_bar_height, was.channel_bar);
        assert_eq!(message_gap, was.message_gap);
        assert_eq!(message_run_gap, was.sender_gap);
        // What the bubble, the reply strip and the menus had written into
        // them, the same in both densities.
        assert_eq!((message_vertical_padding, message_side_margin), (2., 12.));
        assert_eq!((message_text_size, message_line_height), (14., None));
        assert_eq!((message_name_size, message_name_weight), (14. * 0.93, 600.));
        assert_eq!(message_time_size, 12.);
        // 12 and 8 inside the kit's line of 1.
        assert_eq!((bubble_side_padding, bubble_vertical_padding), (13., 9.));
        assert_eq!(
            (bubble_corner, bubble_small_corner),
            (Corner::Auto, Corner::Pixels(5.))
        );
        assert_eq!(bubble_small_corners, SmallCorners::AlwaysBelow);
        assert_eq!(bubble_tail, BubbleTail::None);
        assert_eq!((reply_line_width, reply_corner), (2., Corner::Pixels(6.)));
        let Paddings {
            top,
            right,
            bottom,
            left,
        } = reply_padding;
        assert_eq!((top, right, bottom, left), (4., 8., 4., 2. + 8.));
        assert_eq!(reply_text_size, 14.);
        let corner = match was.look {
            Look::Lines => Corner::Auto,
            Look::Cards => Corner::Pixels(16.),
        };
        assert_eq!((menu_corner, menu_row_corner), (corner, Corner::Auto));
        assert_eq!((menu_side_padding, menu_vertical_padding), (4., 4.));
        assert_eq!((menu_row_height, menu_row_text_size), (None, 14.));
        assert_eq!(
            (menu_row_icon_left, menu_row_text_left),
            (4. + 12., 4. + 12. + 16. + 12.)
        );
        assert_eq!(menu_divider_gap, 4.);
        assert_eq!(search_height, was.search_field);
        assert_eq!(search_result_photo, was.search_photo);
        assert_eq!(search_result_vertical_padding, was.search_inset_y);
        assert_eq!(search_result_gap, was.search_gap);
        assert_eq!(frequent_contact_photo, was.top_photo);
        assert_eq!(card_margin, was.gutter);
        assert_eq!(card_gap, was.bar_gap);
        assert_eq!(card_corner, was.radius);
        // The two bars are named by the height a person sees; what is drawn
        // is still the padding around what they hold.
        let shape = built_in(was.look, was.density);
        assert_eq!(
            shape.pinned_bar_padding(),
            (was.pinned_inset_y, was.pinned_inset_y)
        );
        assert_eq!(shape.pinned_bar_first_guess(), was.pinned_bar);
        assert_eq!(
            shape.composer_padding(),
            (was.composer_inset_y, was.composer_inset_y)
        );
        assert_eq!(shape.composer_field_min_height(), was.composer_field_min_h);
    }
}

/// The rows whose sizes were written into their own renderers.
#[test]
fn contacts_saved_chats_and_results_keep_their_sizes() {
    for at in Situation::ALL {
        let m = Shape::built_in(at);
        let row = m.contact_sizes();
        assert_eq!((row.height, row.photo, row.online), (56., 42., 12.));
        assert_eq!((row.side_padding, row.gap), (8., 12.));
        assert_eq!((row.name.size, row.name.weight), (16., 500.));
        assert_eq!((row.preview.size, row.preview.weight), (14., 400.));
        let row = m.saved_sizes();
        assert_eq!((row.height, row.photo), (64., 46.));
        assert_eq!((row.side_padding, row.gap), (8., 12.));
        assert_eq!((row.name.size, row.name.weight), (14., 600.));
        assert_eq!((row.preview.size, row.time.size), (14., 12.));
        let row = m.result_sizes();
        assert_eq!((row.name.size, row.name.weight), (14., 500.));
        assert_eq!((row.preview.size, row.time.size), (12., 12.));
        assert_eq!((m.unread_dot(), m.call_mark()), (12., 18.));
        assert_eq!(m.chat_sizes().online, 13.);
    }
}

#[test]
fn a_bubble_keeps_what_was_drawn_at_every_text_size() {
    for at in Situation::ALL {
        for setting in 12_u8..=20 {
            let setting = f32::from(setting);
            let bubble = Shape::built_in(at).bubble_sizes(setting);
            assert_eq!((bubble.font, bubble.line), (setting, 1.4));
            assert!((bubble.name.size - setting * 0.93).abs() < 1e-4);
            assert_eq!((bubble.chrome(), bubble.whole_chrome()), (26., 26));
            assert_eq!(
                (bubble.padding(), bubble.time_place(false)),
                ((12., 8.), (12., 7.))
            );
            assert_eq!((bubble.led_chrome(), bubble.beside_picture()), (2., 8.));
            // The usual room for the time wherever it fits, 24 beside it on
            // a picture, 22 beside a caption.
            assert_eq!(bubble.time_room(106., 90.), 106.);
            assert_eq!(bubble.time_room(106., 106.), 106.);
            assert_eq!(bubble.least_picture_with_time(106., 90., 32.), 130.);
            // A longer time gets what it takes.
            assert_eq!(bubble.time_room(106., 120.), 128.);
            assert_eq!(bubble.least_picture_with_time(106., 104., 32.), 136.);
            assert_eq!(bubble.beyond_caption_chrome(), 0);
            assert_eq!((bubble.tail, bubble.beyond_photo_gap()), (None, 0.));
            assert_eq!(bubble.corner_in(18.), 18.);
        }
        let menu = Shape::built_in(at).menu_sizes();
        assert_eq!(
            (menu.row_side(), menu.row_gap(), menu.row_vertical()),
            (12., 12., 6.)
        );
        assert_eq!(menu.inset(), (5., 5.));
    }
}

#[test]
fn the_frame_keeps_its_limits() {
    let lines = Look::Lines.frame();
    assert_eq!((lines.chat_column, lines.drawer_to), (None, None));
    let cards = Look::Cards.frame();
    assert_eq!(cards.chat_column, Some(696.));
    assert_eq!(cards.drawer_to, Some(925.));
}

#[test]
fn a_built_in_style_is_shared_not_copied() {
    let classic = Style::built_in(LayoutStyle::Classic);
    assert!(Arc::ptr_eq(classic, Style::built_in(LayoutStyle::Classic)));
    let at = Situation::of(Look::Lines, Density::Standard);
    assert!(Arc::ptr_eq(classic.shape(at), classic.shape(at)));
}

/// Checks the density table carried before its values moved here.
#[test]
fn built_in_rows_and_bars_hold_what_they_show() {
    for at in Situation::ALL {
        let m = Shape::built_in(at);
        assert!(m.chat_row_photo <= m.chat_row_height, "{at:?}");
        assert!(m.title_bar_height >= m.controls.icon_button(), "{at:?}");
        if let Some(line) = m.chat_row_line_height {
            assert!(2. * line + m.chat_row_text_gap <= m.chat_row_height);
            assert!(line <= m.chat_row_extra_line);
        }
    }
    // A compact search result is as tall as a compact chat row.
    let m = built_in(Look::Lines, Density::Compact);
    let lines = m
        .chat_row_line_height
        .map_or(0., |line| 2. * line + m.chat_row_text_gap);
    let content = lines.max(m.search_result_photo);
    assert_eq!(
        content + 2. * m.search_result_vertical_padding,
        m.chat_row_height
    );
}
