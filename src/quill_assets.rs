//! The asset source: gpui-kit's bundle plus the extra Lucide icons Quill
//! uses. Kept out of `main.rs` so new icons do not grow it.

// The icons the UI uses beyond the kit's default set (not all of Lucide).
gpui_kit::assets::icon_assets!(
    QuillIcons,
    [
        X,
        // Add Story: the search field button, the profile tile and the
        // story menu's Post Story.
        CirclePlus,
        Languages,
        CircleDashed,
        RadioTower,
        ContactRound,
        CircleQuestionMark,
        Captions,
        TextSearch,
        RotateCcw,
        AtSign,
        Paperclip,
        FaceSlightlySmiling,
        Mic,
        Video,
        Send,
        Pin,
        CheckCheck,
        BellOff,
        ALargeSmall,
        Reply,
        Pencil,
        Trash,
        Phone,
        AudioLines,
        Lock,
        // The story editor's unlocked background video.
        LockOpen,
        UserPlus,
        UserX,
        Image,
        Film,
        File,
        ChartBar,
        SquarePlay,
        Timer,
        Play,
        Pause,
        ArrowDown,
        FolderOpen,
        FileText,
        Camera,
        Users,
        Shield,
        Link,
        UserCheck,
        Megaphone,
        PenLine,
        ShieldCheck,
        MessagesSquare,
        Hand,
        LogOut,
        RotateCw,
        Forward,
        Gift,
        Download,
        MessageSquare,
        ChevronLeft,
        ChevronRight,
        Clock,
        ArrowDownAZ,
        CalendarClock,
        ListClock,
        Star,
        Volume2,
        VolumeX,
        Volume1,
        Gauge,
        SkipBack,
        SkipForward,
        Repeat,
        Repeat1,
        Shuffle,
        ArrowDownUp,
        PictureInPicture2,
        // Picture-in-Picture's back-to-viewer button (tdesktop `pipEnlargeIcon`).
        Maximize2,
        Bookmark,
        Bot,
        Quote,
        Copy,
        CircleCheck,
        PinOff,
        CircleStop,
        EllipsisVertical,
        PanelRight,
        List,
        Archive,
        ArchiveRestore,
        Bell,
        Eraser,
        Ban,
        Flag,
        ListChecks,
        MessageSquareDot,
        Crop,
        Undo2,
        MicOff,
        PanelTop,
        VideoOff,
        ScreenShare,
        BadgeCheck,
        Sticker,
        Cake,
        Images,
        Share2,
        NotebookPen,
        Contact,
        Keyboard,
        MousePointer2,
        KeyboardOff,
        SquareSlash,
        Cat,
        Book,
        Banknote,
        Gamepad2,
        Lightbulb,
        Music,
        Luggage,
        Dumbbell,
        GraduationCap,
        Plane,
        MessageCircle,
        Crown,
        Flower,
        House,
        Drama,
        PartyPopper,
        TrendingUp,
        Briefcase,
        BellPlus,
        Tag,
        TagX,
        FaceSlightlySmilingPlus,
        Zap,
        MapPin,
        Link,
        MessageSquareHeart,
        // Revenue and affiliate pages (`ui::earn`).
        Handshake,
        Percent,
        Coins,
        Gem,
        ChartColumn,
        ArrowUpRight,
        // Video editor bar (`ui::video_editor_controls`).
        RotateCwSquare,
        FlipHorizontal2,
        // Suggested posts (`ui::suggested_posts_*`).
        CircleDollarSign,
        // Passkeys (`ui::security::passkeys`).
        UserKey,
        ScanFace,
        // First-run highlights (`ui::first_run_ui`).
        CodeXml,
        Monitor,
        // The QR code box (`ui::peer_qr`).
        QrCode,
        TimerOff,
        // Send Location's Show my location (`ui::location_picker`).
        LocateFixed,
        Sparkles,
        SpellCheck,
        HatGlasses,
        RotateCcwClock,
        Archive,
        SearchX,
        Music,
        CircleDashed,
        CircleMinus,
        ArrowDownLeft,
        ArrowUpRight,
        // Session device pictures and the session box (`ui::security::session_list`).
        Smartphone,
        Tablet,
        Laptop,
        AppWindow,
        // Inline keyboard buy buttons (`ui::message_payments::corner_icon`).
        CreditCard,
        MessageCirclePlus,
        // The story editor's tools.
        Shapes,
        Highlighter,
        Droplet,
        MoveUpRight,
        Type,
        Pen,
        Brush,
        TextAlignStart,
        TextAlignCenter,
        TextAlignEnd,
        Circle,
        RectangleHorizontal
    ]
);

#[derive(Clone, Copy, Default)]
pub(crate) struct QuillAssets;

impl gpui_kit::gpui::AssetSource for QuillAssets {
    fn load(&self, path: &str) -> gpui_kit::gpui::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        // The default bundle errors on unknown paths; fall through to the
        // scoped icons instead of propagating.
        if let Some(png) = quill::app_icon::asset(path) {
            return Ok(Some(std::borrow::Cow::Borrowed(png)));
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            match gpui_kit::assets::Assets.load(path) {
                Ok(Some(data)) => Ok(Some(data)),
                _ => QuillIcons.load(path),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            QuillIcons.load(path)
        }
    }

    fn list(&self, path: &str) -> gpui_kit::gpui::Result<Vec<gpui_kit::gpui::SharedString>> {
        #[cfg(not(target_arch = "wasm32"))]
        let mut out = gpui_kit::assets::Assets.list(path)?;
        #[cfg(target_arch = "wasm32")]
        let mut out = Vec::new();
        out.extend(QuillIcons.list(path)?);
        Ok(out)
    }
}
