# Доступность панели чата и истории сообщений: план реализации

Архитектура и пошаговый план доступности истории сообщений в Quill: обычная навигация по списку (`↑`/`↓` + `Tab`) на всех платформах без плагинов и нативное поддерево `Role::Document` для режима обзора (NVDA-дополнение, а также улучшение JAWS, Narrator, VoiceOver и Orca без WebView).

---

## Архитектура и AccessKit-дерево

### Два уровня взаимодействия
1. **Обычный режим (`Role::List` → `Role::ListItem`, `↑`/`↓` + `Tab`) — работает везде без плагинов**:
   - Один таб-стоп на всю историю (`history_focus`); на несфокусированных строках и hover-кнопках `CornerColumn` таб-стопы подавлены (`.skip_tab_stops(true)`).
   - `↑`/`↓` листают сообщения, разделители дат и плашку непрочитанных; каждый `ListItem` озвучивается целиком через `aria_label` (с разметкой, медиа, опросами, чек-листами и статусами).
   - `Tab` / `Shift+Tab` проходят **только по интерактивным элементам текущего сфокусированного сообщения** (не перескакивая на соседние строки), а на краю выходят наружу к кнопкам перехода (`jump-to-latest`, `@`, ❤️, 📊) и композеру или назад к шапке.
   - `↑`/`↓` с любого внутреннего контрола (кроме открытых `PopupMenu`/`Input`) возвращают фокус на `history_focus` и шагают к соседнему элементу.
   - `Enter` / `Space` / `Shift+F10` действуют на текущий элемент; `Escape` сохраняет обычное поведение `CancelSearch` (закрыть верхний слой, иначе закрыть чат).
2. **Нативное «веб-подобное» поддерево (`Role::Document`) — для режима обзора**:
   - Для **обычных сообщений** в `Role::Document` попадает **только текст сообщения или текст подписи** (с учётом активного перевода / AI-пересказа; у `PaidMedia` — простой текст `PaidCaption`; без текста `Role::Document` не создаётся).
   - Для **поста-статьи [`MessageContent::RichMessage`](src/telegram/envelope/message_content.rs)** в `Role::Document` попадает **всё тело статьи** из [`RichBlock`](src/rich/mod.rs) целиком (без вложенного второго `Role::Document`).
   - Внешний обвес пузыря (реакции, кнопка комментариев, `reply_markup`, медиа-контролы, `link-preview`, отправитель/время, hover-кнопки) **не** попадает в `Role::Document` и остаётся обычными `Tab`-контролами строки.
   - На Windows дополнение NVDA (`appModules/quill.py`) даёт полноценный режим обзора по `Role::Document` (`↑`/`↓` по строкам, `Ctrl+←/→` по словам, `H`/`1`–`6`, `K`, `L`/`I`, `Q`, `T`, `B`, `X`, `NVDA+F7`, `Enter`) без WebView; эта же структура улучшает JAWS (Touch Cursor + опционально Virtual Viewer), Narrator (Scan Mode), VoiceOver (`VO+Shift+Down`) и Orca, и готова к будущему переходу на нативный `UIABrowseModeDocument` в NVDA без аддона.

### Четыре слоя без промежуточного `MessageDoc` (native-first)
1. **[`src/message_a11y.rs`](src/message_a11y.rs)** — единое озвучивание строк истории (`aria_label` при `↑`/`↓`) напрямую по родным типам (`HistoryMessage`, срез альбома, `RichBlock`, `Poll`, `Checklist`).
2. **Маленький общий разборщик текста** (в модуле [`src/text/`](src/text/mod.rs) поверх [`quill::text::styled_runs`](src/text/mod.rs), без правок hotspot-файла [`src/lib.rs`](src/lib.rs)) — общий для `message_a11y` (Этап 2), `text_at` / [`inline_paragraph`](src/ui/message_text/rich_text_reserving.rs) (Этап 2) и [`SelectableRichText`](src/ui/selectable_text.rs) (Этап 3).
3. **Явная opt-in обёртка `message_document_root(("msg-doc", msg_id), ...)`** только в точках монтирования текста/статьи в истории (Этап 3) — **не** в низкоуровневом `text_at`/`rich_text_reserving` (общий `ElementId("msg-rich-text", ...)` в `RichMessage`, `fact_check_text`, `file_album`, опросах, расшифровках и окне перевода → `Duplicate a11y node id` и ложные `Document`) и **не** на всей строке в `wrap_history_row_a11y`.
4. **Локальные ARIA-роли на реальных виджетах** (`Heading` + `aria_level`, `Blockquote`, `Code`, `List`, `Table`, `Group`, `CheckBox`, `RadioButton`, `Button`) + **плоские синтетические дети** точечно внутри [`SelectableRichText`](src/ui/selectable_text.rs).

### Гейт производительности (нулевой оверхед без скринридера)
- Построение `history_row_a11y_name`, нативных ролей и синтетических детей гейтится по `self.a11y_tree_wanted(window)` (`window.is_a11y_active()` или `set_a11y_forced(true)` в тестах и `agent_driver`).
- Дешёвые нативные роли (`Role::Document`, `Heading`, `Blockquote`, `Code`, `Table`) допустимы на всех видимых строках при `a11y_tree_wanted(window)`.
- Тяжёлые синтетические инлайн-узлы `SelectableRichText` (`laid.range_rects(...)` + action listeners) строятся **только на сфокусированной строке** (`row_focused && self.a11y_tree_wanted(window)`).
- Клавиатурная навигация по контролам и инлайн-ссылкам/спойлерам (`Tab` / `Shift+Tab`) работает **и с выключенным скринридером**, вычисляясь на лету только для одной сфокусированной строки и **только пока фокус в истории** (`history_focus.contains_focused(window, cx)` — нулевой оверхед при работе мышью и скролле).

### Иерархия AccessKit-дерева
```text
Role::List ("История сообщений, <название чата>")        ← history_focus (tab_stop: true)
 ├── Role::ListItem ("Сегодня", posinset/setsize)         ← разделитель даты (Action::Click → календарь)
 ├── Role::ListItem ("Непрочитанные сообщения", ...)      ← unread-divider
 ├── Role::ListItem (id, aria_label, posinset/setsize)    ← обычная видимая строка (skip_tab_stops: true)
 └── Role::ListItem (id, aria_label, active_descendant)   ← сфокусированная строка (внутр. таб-стопы активны)
      ├── Role::Document                                  ← только текст/подпись ИЛИ всё тело RichMessage
      │    │                                                (в file_album — свой Document на каждую подпись)
      │    ├── Role::Heading (aria_level = 1..6)          ← нативный RichBlock::Heading
      │    ├── Role::Paragraph (фокус.) / Role::Label     ← msg-par-wrap-* (на фокус. строке — Paragraph
      │    │    ├── StaticText                            │  с плоскими синтетическими детьми SelectableRichText:
      │    │    ├── Role::Link (Action::Click, bounds)    │  ссылки и спойлеры с реальными range_rects)
      │    │    └── Role::Button (spoiler, Action::Click) │
      │    ├── Role::Blockquote / Role::Code              ← нативные quote_block / pre_block
      │    ├── Role::List → Role::ListItem                ← нативный RichBlock::List
      │    ├── Role::Table → Role::Row → Role::Cell       ← нативный RichBlock::Table
      │    └── Role::Group (Collapsible) / медиа / кнопки ← только внутри RichMessage
      └── Контролы пузыря снаружи Role::Document (Tab):   ← плитки альбома, файлы/аудио, link-preview,
          опрос, чек-лист, кнопки бота (reply_markup),      кнопка комментариев, реакции
```

Почему `Role::List` + `Role::ListItem` → `Role::Document`:
- `Role::ListItem` (в отличие от `ListBoxOption`, который в `accesskit_macos` мапится в `AXStaticText` и по ARIA не допускает интерактивных детей) корректно держит вложенную структуру на Windows (`UIA_ListItemControlTypeId`), macOS (`AXGroup`) и Linux (`AtspiRole::ListItem`).
- В обычном режиме нет лишнего «не выделено»; `aria_selected` выставляется только в multi-select.

---

## Ограничения стека и правила CI

### `third_party/gpui` и AccessKit (по исходникам и `Cargo.lock`)
- **[`third_party/gpui/src/elements/div.rs`](third_party/gpui/src/elements/div.rs)**: уже есть `.role(...)`, `.aria_level(...)`, `.aria_position_in_set(...)`, `.aria_size_of_set(...)`, `.aria_row_index/column_index/row_count/column_count(...)`, `.aria_expanded(...)`, `.aria_toggled(...)`, `.on_a11y_action(...)`. Сеттеров `aria_disabled` / `aria_read_only` на `Div` нет (поэтому на Этапе 5 неинтерактивные пункты чек-листа используют `Role::Label` без правок GPUI).
- **[`A11ySubtreeBuilder`](third_party/gpui/src/window/a11y.rs)**: пушит плоские листья (`push_child` → `push_leaf`) без `node_bounds` и без `on_a11y_action`; на Этапе 3 добавить запись `node_bounds`, привязку `Action::Click` (с поддержкой `A11y::replay`) и опционально `url` на `Role::Link` (для AT-SPI `Hyperlink`). Вложенные синтетические контейнеры при native-first не нужны.
- **[`Window::transact`](third_party/gpui/src/window.rs)**: используется в `List::prepaint_items` при `autoscroll`, но **не откатывает `self.a11y`** → при повторном `prepaint` падает `debug_assert!("Duplicate a11y node id")`. Починить на Этапе 3.
- **[`A11yNodeSnapshot`](third_party/gpui/src/window/a11y.rs)**: нет `level`, `row_index`, `column_index`, `row_count`, `column_count` — расширить на Этапе 3 (или проверять через `debug_a11y_tree_json()`).
- **`accesskit_windows 0.35.3`**: мапит `Document`, `Heading` (`UIA_LevelPropertyId`, `AriaProperties="level=..."`), `Link` (`InvokePattern`), `List`/`ListItem`, `Blockquote`, `Code`, `Table`/`Cell`, но **не** выставляет `UIA_HeadingLevelPropertyId` (для клавиши `H` в Narrator Scan Mode) и **не** поддерживает embedded objects в `ITextProvider` (`GetChildren()` пуст, `RangeFromChild()` → `E_NOTIMPL`, `GetEnclosingElement()` → корень `Document`, нет `ITextChildProvider`/`ITableProvider`). Следствие: в NVDA-аддоне используем **Вариант A** — обход UIA-поддерева потомков `Document`.
- **`accesskit_macos 0.27.3`**: апстрим-баг — `Role::Heading` отдаёт `"Heading"` вместо `"AXHeading"` и не пробрасывает `level` в `AXValue`; у `Table` нет `AXRows`/`AXColumns`.
- **`accesskit_atspi_common 0.21.2`**: роли (`Heading`, `Link`, `List`, `BlockQuote`, `Table`, `DocumentFrame`, `DocumentWeb`) мапятся, но нет `Interface::Hypertext`, нет `"level"` в `attributes()`, нет `Interface::Table`/`TableCell`, а `Interface::Document` ставится только на `RootWebArea`/`PdfRoot` (не на `Role::Document`). Эти 3 пробела по уровням заголовков — кандидаты на отдельные PR в upstream AccessKit.

### Лимиты и проверки CI Quill
- **Файлы у лимита 1000 prod-строк (`scripts/check-file-size.sh`)** — не дописывать туда новый код и хелперы, выносить в отдельные подмодули:
  - [`history_a11y.rs`](src/ui/history_a11y.rs) (997), [`selectable_text.rs`](src/ui/selectable_text.rs) (997), [`history_message_list.rs`](src/ui/conversation/history_message_list.rs) (991), [`session_history_row.rs`](src/ui/history/session_history_row.rs) (970), [`rich_text_reserving.rs`](src/ui/message_text/rich_text_reserving.rs) (969), [`audio.rs`](src/ui/message_media/audio.rs) (871).
- **`scripts/check-hotspots.sh` / `scripts/hotspots.txt`**: жёсткий fail CI на правки `src/lib.rs` и `src/ui/mod.rs` вне `mod`-строк (`mod-lines`); правило `≤ 30 веток match` — warning.
- **`scripts/check-lang.py`**: жёсткие проверки `LNG-REUSE` (переиспользовать существующие `lng_*`, не дублировать текст в новых `qll_*`), `UNUSED` (не оставлять неиспользуемые ключи) и `DIRECT` (не хардкодить английские строки прямо в `.aria_label(...)`).
- **Panic-safety**: `#![deny(clippy::indexing_slicing)]`, без новых `unwrap`/`expect`/`panic!`.

---

## Этап 1. Каркас списка, Tab-фокус и навигация — ✅ выполнено в PR #1800 (`09b454bf`)

Влито в `main`. База и инварианты, на которые опираются Этапы 2–6:
- **Список и границы**: `history_focus` (`tab_stop(true)`) и `Role::List` висят на `viewport` через [`MessageScroller::with_viewport`](third_party/gpui-component/src/message_scroller.rs) (`pinned_messages/view.rs` сохранил `Role::Log`); `jump-to-latest`, угловые кнопки (`@`, ❤️, 📊), `floating-date-pill` и `Retry` — соседи снаружи `Role::List`.
- **Строки списка**: строгий `Role::List → Role::ListItem` с 1-based `aria_position_in_set`/`aria_size_of_set` (`HistoryA11yPositions`) для сообщений (`("history-a11y-row", id)`), дат (`("history-a11y-day", day_number)` по `civil.day_number()`, `Enter`/`Space`/`Action::Click` → календарь) и `unread-divider`; единые плейсхолдеры `history_placeholder_list` / `history_placeholder_list_inline`.
- **Порядок `Tab` в Floating** (`Sidebar → Header → History → Composer → InfoPanel`): stateless `div().tab_group().tab_index(...)` без `.id(...)` в [`floating_column.rs`](src/ui/app_slice/floating_column.rs) и [`shell_layout/view.rs`](src/ui/shell_layout/view.rs) (Classic и z-order не затронуты); `KeyboardHome` в главном окне и [`ChatWindowView`](src/ui/chat_window/view.rs) (кэширует `composer_focus` и `history_focus` рядом с `images` — без конфликта со `swap_slot`).
- **Изоляция таб-стопов и мышь**:
  - `TabStopMap::{begin_skip, end_skip}`, `TabStopOperation::{SkipStart, SkipEnd}` (+ `replay`) и `InteractiveElement::skip_tab_stops(bool)` в [`tab_stop.rs`](third_party/gpui/src/tab_stop.rs) и [`div.rs`](third_party/gpui/src/elements/div.rs) (без отдельного `Window::with_skip_tab_stops`; зафиксировано в `third_party/gpui/QUILL-CHANGES.md`).
  - Внутренние таб-стопы строки открыты только при `row_focused && history_focus.contains_focused(window, cx)`.
  - Hover-кнопки [`CornerColumn`](src/ui/history/corner_column.rs) (`untabbed`, после `#1799`) всегда с `.skip_tab_stops(true)`; пункт «Пересказать пост» / «Показать оригинал» добавлен в контекстное меню (`order::SUMMARIZE = 52`, `summary_menu_row` в [`summary_ui.rs`](src/ui/summary_ui.rs)) строго при `offers_summary(message, session)`.
  - Строго ЛКМ (`MouseButton::Left`) по строке тихо якорит `chat_ui.focus` без фокус-кольца (ПКМ фокус не меняет, клик по пустому фону оставляет `current == None`); клавиатурное фокус-кольцо через [`pressable::focus_ring(cx.theme())`](src/ui/pressable.rs) (`.rounded_md()` / `.rounded_full()`, скрывается в multi-select).
- **Клавиатура, оверлеи, multi-select**:
  - `↑`/`↓`/`PgUp`/`PgDn`/`Home`/`End` (посадка `RowTop` ниже floating header pill в [`landing.rs`](src/ui/conversation/landing.rs)), `Action::Focus`/`ScrollIntoView` под `HISTORY_OPEN_LAYERS` ([`esc_stack.rs`](src/ui/esc_stack.rs)) + `!passcode.is_locked()`, `Shift+F10` меню, `Escape` = `CancelSearch`.
  - В multi-select `↑`/`↓` пропускают даты/плашку, `aria_selected` на `Role::ListItem` (у альбомов `true`, когда выделены все сообщения группы).
- **Швы и инварианты для Этапов 2–3**:
  - **Шов Этапа 2**: `history_row_a11y_name(row)` в [`src/ui/history_a11y_render.rs`](src/ui/history_a11y_render.rs) (~590 строк; вызов только при `a11y_tree_wanted(window)`).
  - **Шов Этапа 3**: `row_focused` из `history_a11y_row_focus` ([`src/ui/history_a11y_render.rs`](src/ui/history_a11y_render.rs)), явная обёртка `message_document_root` в точках монтирования истории и [`SelectableRichText`](src/ui/selectable_text.rs).
  - **Первый кадр фокуса**: `begin_history_a11y_frame` / `anchor_history_a11y_entry` якорят стартовую строку в первом же кадре фокуса (чтобы быстрый второй `Tab` попадал внутрь до отложенного `history_a11y_focus_sync`), не сбивая валидный курсор и `selection_anchor` (в неактивном окне `HistoryFocus` остаётся `Away`).
  - **Гард `PopupMenu` / `Input`**: `history_a11y_key` возвращает `Some(false)` при `Self::focus_is_within(window, &["PopupMenu", "Input"])`, а `history_overlay_blocked` учитывает открытый `PopupMenu` — соблюдать во всех обработчиках Этапа 3.
  - **Модальность в тестах**: `window.focus_next(cx)` не переводит input modality в `Keyboard` (использовать `simulate_keystrokes("tab")`).

---

## Этап 2. Базовое озвучивание сообщений, разметка, `RichMessage`, медиа/альбомы и контролы по `Tab`

Цель: компактный, но закрывающий 90% ежедневных сценариев этап — новый общий разборщик текста и фикс утечки спойлеров, обновлённые статусы/отправители/короткие ответы, разметка обычного текста и `RichMessage`, чистые статусы медиа/альбомов/транскрипций/переводов и правка базовых контролов по `Tab`. *(Опросы, чек-листы, `PaidMedia`, сторис, редкие карточки, расширенные сервисные строки, спец-поля и расширенные реакции/теги вынесены в **Этап 5** после NVDA-аддона.)*

### 2.1. Общий разборщик текста, спойлеры и `inline_paragraph`
- [ ] Развивать [`src/message_a11y.rs`](src/message_a11y.rs) как чистый библиотечный модуль без UI-зависимостей (473 prod-строки; **не дробить заранее** — выносить в `src/message_a11y/` только при приближении к лимиту 1000 строк).
- [ ] Добавить маленький общий разборщик форматированного текста в [`src/text/`](src/text/mod.rs) поверх [`quill::text::styled_runs`](src/text/mod.rs) (**без правок hotspot-файла [`src/lib.rs`](src/lib.rs)**):
  - `split_text_blocks(&[TextRun])`: чисто синтаксический разбор (`BlockQuote(range)`, `CodeBlock(index)` — одиночный `pre`-ран **не** склеивать с соседними, `Paragraph(range)`), общий для `message_a11y` и `text_at` в [`rich_text_reserving.rs`](src/ui/message_text/rich_text_reserving.rs); в `text_at` на ветке `CodeBlock(index)` **сохранять вызов `paint_text_run`** (иначе удаление `paint_text_run` сделает `Q_MISC_REVEAL_SPOILER` и `Q_MISC_CUSTOM_EMOJI` неиспользуемыми в `check-lang.py`), а в `message_a11y` на `CodeBlock(index)` сначала проверять скрытый спойлер (`quote` → скрытый спойлер → `pre`, без вставки `custom_emoji` перед `pre`, 1:1 с `paint_text_run` в [`message_text/mod.rs`](src/ui/message_text/mod.rs));
  - инлайн-группировка (обычный текст, `LinkTarget::Url`, скрытый/раскрытый спойлер, fallback-текст custom emoji): **склеивать соседние видимые раны с одинаковым `LinkTarget::Url`** и собирать текст ссылки из видимых `run.text` (fallback на `url`, только если видимый текст пуст) — т.к. [`styled_runs`](src/text/mod.rs) копирует весь текст `TextUrl` в `label` каждого под-рана, иначе `[click ||secret||](url)` утечёт спойлером, а `[click **here**](url)` прозвучит дважды;
  - без YAGNI в Этапе 2: **не** добавлять в модель `run_range` и `is_inline_code` (если понадобятся на Этапе 3 — добавятся там) и **не** трогать [`paragraph.rs`](src/ui/message_text/paragraph.rs) / `measure.rs` (единственный prod-caller `paragraph_text` для рендера — `inline_paragraph`).
- [ ] **Единая схема ключей спойлеров с [`Revealed`](src/ui/message_text/revealed.rs)**:
  - перенести `Revealed` / `RunKey` и `rich_part_first_run(block, part) -> usize` (оставить `usize`, чтобы не переписывать UI) в [`src/text/`](src/text/mod.rs), а `media_key` (сохранив имя `media_key`!) — в существующий [`src/media_spoiler.rs`](src/media_spoiler.rs), оставив однострочные re-export'ы в [`src/ui/message_text/revealed.rs`](src/ui/message_text/revealed.rs) и [`src/ui/spoiler_fx.rs`](src/ui/spoiler_fx.rs) (**ноль правок `src/lib.rs`**);
  - текстовые спойлеры: `(chat_id, msg_id, first_run + offset, is_caption)` по индексу `TextRun` из `styled_runs`, со сдвигом `rich_part_first_run` для `RichMessage` (`fact_check_text` — на Этапе 5);
  - медиа-спойлеры: `quill::media_spoiler::media_key` (`u64::MAX, false`);
  - соседние скрытые текстовые спойлер-раны схлопывать в один токен `"Spoiler"` (`keys::MENU_FORMATTING_SPOILER` из [`lang/en/chat.strings`](lang/en/chat.strings) — **не** `SR_MESSAGE_SPOILER`, т.к. это `"Hidden media"` для медиа-спойлеров!);
  - скрытый спойлер **подавляет** вложенные ссылки и код; раскрытый спойлер читается как обычный текст без пометки.
- [ ] **Починить двойной баг строго в [`inline_paragraph`](src/ui/message_text/rich_text_reserving.rs)** (не трогая `paragraph_text` и `measure.rs`):
  - сейчас `let label = text.clone()` берёт строку уже после подмены custom/sprite emoji на `\u{2003}` (`EMOJI_PLACEHOLDER`), и в тот же `Role::Label` утекают скрытые спойлеры;
  - **не удалять `Role::Label` на Этапе 2** (нужен `agent_driver` и экранам вне истории) — собирать `accessible_label` через чистый хелпер `plain_accessible_text(runs, first_index, msg_key, is_caption, revealed)` в [`src/text/`](src/text/mod.rs) (fallback-эмодзи без `\u{2003}` + `Spoiler` для скрытых спойлеров, **без** словесных вставок «ссылка»/«цитата», которые живут только в `message_a11y`), и опускать `Role::Label`, если `label.trim().is_empty()` (не `is_empty()`, т.к. `text_at` эмитит `"\n"`-параграфы между `quote`/`pre`).

### 2.2. Порядок и состав `aria_label` на `ListItem` (`↑`/`↓`)

Порядок строк в [`message_accessibility_name`](src/message_a11y.rs) (сервисные строки возвращают `service_text` без блоков 1–5; для пузырей — схема Unigram с сохранением привычного порядка полей Quill; блоки с `*` дорабатываются на Этапе 5 — существующий вывод `fact_check.text` в Этапе 2 сохранять, на Этапе 5 добавятся префикс и разбор `entities`):
```text
1. Начало:   [Failed | Sending (все исходящие)] [Not seen (доставленные, не канал/Saved)]
             [Имя отправителя (только входящие в личке/группах или автор оригинала в Saved)]
2. Заголовки: [via @bot] → [Короткий ответ: имя] → [Переслано от ...]
3. Контент:  [Translated | AI summary] → [Медиа / Альбом / Опрос* / Чек-лист* / Карточка*]
             → [Транскрипция] → [Текст / Подпись с разметкой] → [Fact check*] → [Pinned]
             → [Таймеры* / Предложенный пост*]
4. Статус:   [Sent | Received (опускается при Sending/Failed)] [edited] [at HH:MM]
             [Seen (прочитанное, не канал/Saved)] [N views] [author_signature] [N replies]
5. Реакции:  [Reactions: ... | Tags*:]
```
*(Превью ссылки `link_preview` в `aria_label` на `ListItem` **не** включается — даже при пустом тексте, как в Unigram; оно озвучивается на отдельной кнопке `link_preview_card` по `Tab`.)*

Локализация новых служебных меток в Этапе 2:
- Все доступные ключи переиспользовать из `lng_*` и существующих ключей (требование `LNG-REUSE` в [`scripts/check-lang.py`](scripts/check-lang.py)): в т.ч. `keys::INFO_LINK_LABEL`, `keys::MENU_FORMATTING_SPOILER`, `keys::Q_CHAT_BLOCK_QUOTE` (`"Block quote"`), `keys::Q_MISC_REPLY` (`"Reply"`), `keys::INLINE_BOT_VIA` (`"via {inline_bot}"`), `keys::REPLIES_HEADER` (`"{count} replies"` через `trn` / `replies_link_label`), `keys::Q_MEDIA_COUNT_{PHOTOS,VIDEOS,FILES,AUDIO}`, `keys::IMPORTED`, `keys::Q_OPS_DOWNLOAD_PAUSED`, `keys::Q_OPS_DOWNLOAD_FAILED`, `keys::SR_MESSAGE_NOT_DOWNLOADED`, `keys::SR_MESSAGE_NOT_PLAYED`, `keys::Q_MISC_CANCEL_DOWNLOAD`, `keys::MAC_MENU_PLAYER_PAUSE`, `keys::Q_MEDIA_VIEW_ONCE`, `keys::Q_AV_TRANSCRIBING`, `keys::Q_AV_TRANSCRIPTION_FAILED`, `keys::NEWS_TRANSLATED`, `keys::SUMMARIZE_HEADER_TITLE`, `keys::Q_CHAT_LINK_PREVIEW`.
- Для отсутствующих в `lng_*` структурных маркеров добавлять новые `qll_*`-ключи **только в `lang/en/*.strings`** в привычном стиле объявлений NVDA (`Out of block quote`, `Code` / `Out of code`, `Heading level {level}`, `List with {count} items` / `Out of list`, `Table with {rows} rows and {cols} columns` / `Out of table`, `Checked` / `Not checked`, `Collapsed`, `Not fully loaded`) — без добавления переводов в `lang/{ru,it,zh-hans,zh-hant}/` в рамках этого PR (оверлеи переводятся отдельно, и не копируют GPL-файлы `.po` из NVDA — см. [`docs/decisions/language-packs.md`](docs/decisions/language-packs.md)). В строках с многоточием использовать символ `…` (`\u{2026}`), не `...` (тест `english_strings_use_the_ellipsis_character` в [`src/lang/tests.rs`](src/lang/tests.rs)).

Правила и точные форматы Этапа 2:
- [ ] **CI-совместимые типы в `MessageA11yContext`** (строго под [`scripts/check-implicit-state.py`](scripts/check-implicit-state.py) и [`scripts/check-stage-enums.py`](scripts/check-stage-enums.py)):
  - `ChatA11yKind { DirectOrGroup, Channel, SavedMessages }` (**не** `is_saved: bool` — `saved` в `STAGE_WORDS`!; `SavedMessages` определять строго по `session.is_saved_messages(chat_id)`, независимо от `sublist`, чтобы внутри Saved-сублиста не всплывали `Not seen`/`Seen`);
  - `TextTransform { Original, Translated, AiSummary }`;
  - `ReplyA11yView` (или `A11yReply` — имя обязано заканчиваться на суффикс из `NOT_A_STAGE`, т.к. вариант `Loading` входит в `IN_FLIGHT`);
  - колбэк статуса файла `&dyn Fn(FileId) -> (DownloadStatusView, Option<i64>)` поверх существующего [`quill::state::DownloadStatusView`](src/state/domains/media/downloads.rs) (**не** вводить `FileA11yStatus::Downloading`, который роняет `check-stage-enums.py`): `DownloadStatusView::Done` вычислять через `file_is_ready` (учитывает `FolderSaves`), остальные ветки — через `downloads.status(...)`.
- [ ] **Начало строки (отправитель и статус исходящего)**:
  - на своих исходящих **не** озвучивать `Me` (ни в личке, ни в группах, ни в каналах, ни в Saved Messages); учитывать и `chrome.outgoing`, и `ChatA11yKind::Channel` (для админского поста канала при `OwnPost::Incoming` `chrome.outgoing == false`, хотя `message.is_outgoing == true`);
  - на постах канала (от имени самого канала) **не** озвучивать название канала;
  - на **всех** входящих сообщениях в личке и группах озвучивать имя отправителя;
  - в Saved Messages при `session.threads.saved.sublist.is_none()` проверять напрямую `chrome.forward_header`: если `!header.name.is_empty()` и это не пересылка самому себе (`ForwardLink::User(UserId(me))`), поднимать `header.display_name()` (сохраняя `Канал (Автор)`) в начало строки без дубля `Forwarded from <тот же>`, сохраняя пометку `header.imported` (`keys::IMPORTED`), если она есть (**не** использовать `saved_chrome` из [`saved_sender.rs`](src/ui/history/saved_sender.rs) — в дефолтных стилях он `Shown::Hidden` и отфильтровывает `message.is_outgoing == true`);
  - **статус отправки (`Failed` / `Sending`)** звучит в начале для **любого** исходящего **по `message.is_outgoing`** (не по `chrome.outgoing`, который `false` для `OwnPost::Incoming` в каналах; включая каналы и Saved Messages — в Saved при `Sending`/`Failed` допустима пара `Sending` + автор оригинала);
  - **статус прочтения (`Not seen`)** звучит в начале только для доставленного непрочитанного исходящего (`ChatA11yKind::DirectOrGroup`); если **прочитано** — в начале **пусто**;
  - статус выделения в `aria_label` **не** дублировать (`aria_selected` уже на `Role::ListItem`).
- [ ] **Заголовки до контента**:
  - `via @bot` — всегда, когда задан (даже если имя отправителя пустое); перевести на `keys::INLINE_BOT_VIA` (`"via {inline_bot}"`, нормализуя ведущий `@`) и удалить `keys::Q_MEDIA_A11Y_VIA_BOT` (чинит существующий прод-баг `"via @@bot"`, т.к. [`via_bot_label`](src/state/session_reply.rs) уже добавляет `@`);
  - **ответ (`ReplyHeader`)** — укоротить как в Unigram до **только имени без текста исходного сообщения**: обычный — `In reply to {name}` (чужой чат — `header.name_line()` = `{name} › {chat}`, ответ себе берёт имя из [`session_reply.rs`](src/state/session_reply.rs) без `SR_FROM_ME`, при `Ready` и `name_line() == None` — `keys::Q_MISC_REPLY` `"Reply"`), на историю — `In reply to story from {name}` (при `name == None` — `In reply to story`), на удалённое — `In reply to deleted message`, `Loading` — `keys::Q_MISC_REPLY` `"Reply"`;
  - **пересылка (`ForwardHeader`)** — через `header.display_name()` (включая `Канал (Автор)`) и пометку импорта (`header.imported`, `keys::IMPORTED`).
- [ ] **Разметка текста (`FormattedText`) и [`MessageContent::RichMessage`](src/telegram/envelope/message_content.rs)**:
  - использовать `effective_content(&message.content, message.ephemeral.as_ref())` для ephemeral-сообщений ботов (как в [`session_history_row.rs`](src/ui/history/session_history_row.rs), иначе `ListItem` и `Role::Document` на Этапе 3 разойдутся);
  - **начертания (`Bold`, `Italic`, `Underline`, `Strikethrough`) и инлайн-код (`Code`)** — **не** объявлять;
  - **ссылки**: только для `LinkTarget::Url { url, label }` (покрывает и `TextEntityKind::Url`, и `TextEntityKind::TextUrl`) — группируя соседние видимые раны одной ссылки из 2.1, формат **`Link <видимый текст>`** (или **`Link <url>`**, если видимый текст пуст / голый `Url`; `keys::INFO_LINK_LABEL`); остальные `LinkTarget` (`@user`, `#tag`, `$USD`, `/cmd`, email, телефон, карта, TON, таймкод, дата) — обычный текст без префикса;
  - **спойлеры**: скрытые схлопываются в один `Spoiler` (`keys::MENU_FORMATTING_SPOILER`, подавляя вложенные ссылки/код); раскрытые — обычный текст;
  - **цитаты (`BlockQuote`, `ExpandableBlockQuote`) — как визуально**: обычная/развёрнутая — `Block quote` (`keys::Q_CHAT_BLOCK_QUOTE`) … `Out of block quote`; свёрнутая (`quote_collapses && !revealed.quote_expanded(&key)`) — `Block quote, collapsed` + усечённый текст (`collapsed_quote_len`) + `Out of block quote`;
  - **блоки кода (`Pre`, `PreCode { language }`)**: `Code` (без языка) или `Code, {language}` (с языком) → полный текст кода без обрезки → `Out of code`;
  - **заголовки (`RichBlock::Heading`)**: `Heading level {level}, {text}`;
  - **списки (`RichBlock::List`)**: `List with {count} items` → пункты → `Out of list`; маркеры сохранять (`item.label`, если задан, иначе `1.` для `ordered` или `•` для маркированного); пункты с чекбоксом (`item.checked: Some(true | false)`) — `Checked, {text}` / `Not checked, {text}`;
  - **таблицы (`RichBlock::Table`)**: `Table with {rows} rows and {cols} columns` → строки построчно, непустые ячейки внутри строки через ` | ` → `Out of table`;
  - **`RichBlock::Collapsible`**: читать `header` и `body` как обычные блоки (пока блок статический в UI);
  - **встроенные медиа статьи**: `File: {file_name}, {caption}` / `Photo: {caption}` / `Video: {caption}` (`lng_in_dlg_file`/`photo`/`video`, пустые части опускать);
  - **прочее**: `Paragraph.buttons`, `ButtonRow`, `Divider`, `Empty`, `Unsupported` — пропускать; при `!is_full` в конце статьи добавлять `Not fully loaded`; не добавлять итоги по интерактивам («2 ссылки, 3 кнопки») и не включать `reply_markup`.
- [ ] **Основные вложения, альбомы (`HistoryRow::Album`), транскрипции и переводы**:
  - одиночное сообщение (1 файл/аудио/фото/видео/GIF/стикер/голосовое/кружочек) озвучивается целиком на `ListItem`;
  - статус файла через [`DownloadStatusView`](src/state/domains/media/downloads.rs) (`Done` / `Downloading` / `Paused` → `keys::Q_OPS_DOWNLOAD_PAUSED` `"Download paused"` / `Failed` → `keys::Q_OPS_DOWNLOAD_FAILED` `"Download failed"` / `Idle` → `keys::SR_MESSAGE_NOT_DOWNLOADED`, с `Done` через `file_is_ready` в [`src/ui/message_media/mod.rs`](src/ui/message_media/mod.rs) для учёта `FolderSaves`): **единообразно для всех медиа и файлов (включая `Photo`)** на `ListItem` **не** озвучивать `Downloaded` (`Done`) — озвучивать статус загрузки только когда файл не `Done` (для `Photo` считать `Done`, если скачан **хотя бы один** `PhotoSize` из `photo.sizes`, как в `photo_display_path`, иначе брать статус по `photo.open_file_id()`; при `photo.is_secret && photo.sizes.is_empty()` статус загрузки не добавлять); убрать разрешение `{width}×{height}` у `Photo` и `Video`; у голосовых (`VoiceNote`) и кружочков (`VideoNote`) не озвучивать `Played` — оставлять только `Not played` (`keys::SR_MESSAGE_NOT_PLAYED`) **и для входящих, и для исходящих** (пока не прослушано/не просмотрено); статус воспроизведения (`Playing` / `Paused`) на `ListItem` **не** добавлять (он отражается на кнопке внутри по `Tab`);
  - медиа-спойлеры (`Photo`/`Video`/`Animation` через `quill::media_spoiler::media_key`) и view-once `is_secret` (`View once` через `keys::Q_MEDIA_VIEW_ONCE` рядом с типом медиа, включая `VideoNote` в [`video_note.rs`](src/ui/message_media/video_note.rs));
  - транскрипции голосовых/кружков: проверять `!transcript_closed`, учитывать `TranscriptView::Cleaned` (кроме secret-чатов, включая `TranscriptFixStage::Fixed`, прогоняя `entities` через разборщик 2.1 с `Revealed::default()` и `is_caption = false` — как в [`audio.rs`](src/ui/message_media/audio.rs)) — готовая: `Transcript: {text}`, `Pending`: `Transcribing…` (`keys::Q_AV_TRANSCRIBING`), `Error`: `Transcription failed: {message}` (`keys::Q_AV_TRANSCRIPTION_FAILED`);
  - агрегация альбома: отправитель, заголовки, время, статус доставки, подпись канала и просмотры — с первого элемента; реакции — с [`album_reactions_owner`](src/ui/history/reaction_chip_row.rs) (перенести её в `src/message_a11y.rs` или реэкспортировать в [`history/mod.rs`](src/ui/history/mod.rs), т.к. `mod reaction_chip_row` приватный); закреп и редактирование — с любого; при `messages.len() == 1` — fallback в одиночное сообщение;
  - альбом (2+ элементов) на `ListItem`: компактная сводка (идея Unigram, через `keys::Q_MEDIA_COUNT_{PHOTOS,VIDEOS,FILES,AUDIO}`) + общая подпись **строго при ровно 1 подписи** (`3 photos, <подпись>`, `3 photos, 1 video, <подпись>`, `3 files, <подпись>`, `4 audio files, <подпись>`); при 0 или 2+ индивидуальных подписях — только сводка (без списка имён файлов и без «с подписями»);
  - переводы и AI-пересказ ([`rows_cache.rs`](src/ui/conversation/rows_cache.rs), [`translate_bar_view.rs`](src/ui/translate_ui/translate_bar_view.rs), [`summary_ui.rs`](src/ui/summary_ui.rs)): [`apply_chat_translation`](src/ui/translate_ui/translate_bar_view.rs) уже подменяет `message.content` до `HistoryRow` **и для перевода, и для AI-пересказа** (не подменять дважды!), добавить `HistoryRowsKey::is_main_history(&self)` (поле `list` приватное — индикация строго в `main_rows_input`, не в `topic_rows_input`/`thread_rows_input`/`saved_rows_input`, где `translated: None`); для `TextTransform::Translated` повторить точные условия из `apply_chat_translation`: `(session.chat_auto_translate(chat_id) || !message.is_outgoing)` и `Translation::Done { .. } | Translation::DoneRich(_)`; для альбома из 2+ элементов проверять перевод / AI-пересказ **строго на единственном элементе с подписью** (`captioned_count == 1`), а не на `messages[0]` и не слепым `any`; выводить `Translated` (`keys::NEWS_TRANSLATED`, без языка) или `AI summary` (`keys::SUMMARIZE_HEADER_TITLE`), при одновременном переводе и AI-пересказе — **только `AI summary`**.
- [ ] **Хвост статусной строки и базовые реакции на `ListItem`**:
  - `Sent` / `Received` + `edited` + `at HH:MM` (`message_time_hhmm` уже учитывает `ClockStyle`) — для `Sending`/`Failed` опускать `Sent`/`Sending`/`Failed` в блоке 4 (оставить `[edited] [at HH:MM]`, т.к. статус отправки уже прозвучал в начале);
  - **`Seen` (`keys::SR_MESSAGE_SEEN`) в конце** для прочитанного исходящего (`ChatA11yKind::DirectOrGroup`);
  - просмотры (в текущем стиле Quill) + `author_signature` (скрывая у пересланных постов, как в [`row_parts.rs`](src/ui/history/row_parts.rs)) + число ответов в группах: поднять видимость [`reply_bar_kind`](src/ui/history/row_parts.rs) до `pub(in crate::ui)` **и реэкспортировать в [`history/mod.rs`](src/ui/history/mod.rs)** (`mod row_parts` приватный), брать `ReplyBarKind::Replies` при `reply_count > 0` (для альбома искать по всем `messages` через `find_map`, как в [`history/mod.rs`](src/ui/history/mod.rs) и [`file_album.rs`](src/ui/history/file_album.rs); скрыто внутри открытого треда) и форматировать через готовый [`quill::state::replies_link_label`](src/state/thread_types.rs) (`trn(keys::REPLIES_HEADER, count)`); число комментариев канала на `ListItem` **не** озвучиваем (кнопка комментариев остаётся по `Tab`);
  - базовые эмодзи-реакции оставить в компактном стиле Quill (`Reactions: 👍 2, ❤️`); расширенные реакции (`CustomEmoji`/`Paid`) и теги Saved Messages — в Этапе 5.

### 2.3. Правки базовых интерактивных контролов внутри сообщений (`Tab`) — по файлам
*(В обычном альбоме подпись конкретного элемента остаётся в конце метки его основной кнопки — в т.ч. когда подпись в альбоме ровно одна; не дублируется только общая подпись контейнера `PaidMedia`. В `album_tile`, `document_chip`, `thumbed_document_chip` и `audio_row` передавать компактный `Option<MediaItemA11y { position: Option<(usize, usize)>, caption: Option<String> }>`, где `caption` уже санитайзнут caller'ом — [`history/mod.rs`](src/ui/history/mod.rs) / [`file_album.rs`](src/ui/history/file_album.rs) уже имеют `&Revealed`, без проброса `&Revealed` в `paid_media.rs` и `sponsored.rs`.)*
- [ ] **[`src/ui/history/album_tile.rs`](src/ui/history/album_tile.rs) и [`src/ui/message_media/surfaces.rs`](src/ui/message_media/surfaces.rs)**:
  - не брать позицию плитки из `item_offset` (для обычных альбомов он всегда `0`, а индексом служит только у `PaidMedia`) — передать `Option<MediaItemA11y>` (обновить оба caller'а: [`history/mod.rs`](src/ui/history/mod.rs) и [`paid_media.rs`](src/ui/message_media/paid_media.rs));
  - метка плитки: `Тип N из M, [длительность/спойлер], [подпись элемента в конце]` (у `PaidMedia` общую подпись на плитках не дублировать);
  - в `spoiler_cover` передать `SpoilerCoverMode { Interactive(SharedString), Fading }`: при `Interactive(label)` прокидывать контекстный `aria_label` из обоих caller'ов (`album_tile.rs` и одиночные медиа в [`session_history_row.rs`](src/ui/history/session_history_row.rs); хелпер сборки метки спойлера держать в `surfaces.rs` / `message_a11y.rs`, чтобы не раздувать `session_history_row.rs` у лимита 1000 строк); при `Fading` не вешать `Role::Button`, `tab_index(0)`, `cursor_pointer` и `on_click` (чинит кнопку-внутри-кнопки на 200 мс в обоих местах);
  - при `upload.is_some()` убрать кнопку-внутри-кнопки (`upload_layer` → `picture_disc` внутри кликабельной кнопки) в `album_tile.rs` (не вешать `Role::Button`/`tab_index(0)`/`on_click` на `frame` либо вынести `upload_layer` сиблингом) и в `video_attachment` ([`src/ui/message_media/visual.rs`](src/ui/message_media/visual.rs) — обернуть через sibling `with_upload`, как в `photo_attachment`).
- [ ] **[`src/ui/message_media/document.rs`](src/ui/message_media/document.rs) + [`src/ui/history/file_album.rs`](src/ui/history/file_album.rs)**:
  - вынести общий ~15-строчный хелпер формирования `aria_label` документа в `document.rs` (переиспользуется и в `document_thumbed.rs`);
  - убрать двойной tab-стоп `doc-disc` + `doc-chip-name` и ложное «Open document …» на нескачанном файле;
  - перенести имя файла + размер (+ `N из M` и подпись из `MediaItemA11y`) на `doc-disc` (и при `upload.is_some()` — контекстный label на `row_disc` в [`upload.rs`](src/ui/message_media/upload.rs), обновив **все 4 caller'а**: `document.rs`, `document_thumbed.rs`, `audio_row` и `voice_note_row` в `audio.rs`);
  - добавить имя файла (без `N из M` и без подписи) на вторичные `doc-action`/`doc-quick-look`/`doc-pause`;
  - снять `Role::Button` и `tab_index(0)` с `doc-chip-name`, сохранив клик мышью.
- [ ] **[`src/ui/message_media/document_thumbed.rs`](src/ui/message_media/document_thumbed.rs)** (документы с миниатюрой, куда делегирует `document_chip`; учесть также 3-го caller в [`src/ui/sponsored.rs`](src/ui/sponsored.rs)):
  - на основной кнопке `doc-thumb` через общий хелпер из `document.rs` добавить ветку `failed_now` (Retry), размер и `MediaItemA11y`;
  - добавить имя файла (без `N из M` и подписи) во вторичные `doc-action`/`doc-quick-look`;
  - при `upload.is_some()` не вешать `Role::Button`/`tab_index(0)`/`on_click(open)` на `picture_box` (убирает кнопку-внутри-кнопки с `upload_disc`, контекстный label идёт на `row_disc`; у `doc-chip-name` здесь уже нет `Role::Button`/`tab_index(0)`, `doc-pause` нет).
- [ ] **[`src/ui/message_media/audio.rs`](src/ui/message_media/audio.rs)**:
  - добавить название/исполнителя (+ `MediaItemA11y`) на `audio-play` в обеих ветках (с обложкой и через `action_disc`, расширив его `label` с `&'static str` до `impl Into<SharedString>`, а при `upload.is_some()` — контекстный label на `row_disc` в `audio_row` и `voice_note_row`);
  - в `voice-play` собирать метку как `{Play voice message | Pause}, {duration}, [Not played]` (при воспроизведении оставить существующий `keys::MAC_MENU_PLAYER_PAUSE` `"Pause"` без нового ключа; `[Not played]` проверять строго по `!note.is_listened`, **не** по локальному `unheard`, который пропускает исходящие) и использовать `keys::Q_MISC_CANCEL_DOWNLOAD` (`"Cancel download"`) вместо `SR_MESSAGE_DOWNLOADING` при активной загрузке (для `audio-play` и `voice-play`).
- [ ] **[`src/ui/message_media/video_note.rs`](src/ui/message_media/video_note.rs)**: при `blocked` (`note.is_secret == true`) или `upload.is_some()` не вешать `Role::Button`, `tab_index(0)`, `cursor_pointer` и `on_click` на `video-note-circle` (убирает мёртвый таб-стоп на view-once кружке и кнопку-внутри-кнопки с `upload_layer`; `speed_pill` внутри при проигрывании со звуком остаётся известной мелочью вне этого фикса).
- [ ] **[`link_preview_card`](src/ui/message_text/rich_text_reserving.rs)**: вынести ~15-строчный хелпер `link_preview_a11y_label(preview, now)` в [`src/message_a11y.rs`](src/message_a11y.rs) (саму `link_preview_card` оставить в `rich_text_reserving.rs`, не превышая лимит 1000 строк) — формат `Link preview: {SiteName}, {Title}, {Description}, {button_label}` (`keys::Q_CHAT_LINK_PREVIEW`, пустые части опускать; включать `preview.button_label(...)`, если задана, т.к. вся карточка — одна `Role::Link`; fallback на `display_url` / `Link preview` вместо общего «Open link preview»; в `ListItem` превью ссылки не дублируется).

### 2.4. Подключение, документация и тесты Этапа 2
- [ ] Подключить обновлённое озвучивание в `history_row_a11y_name(row)` в [`src/ui/history_a11y_render.rs`](src/ui/history_a11y_render.rs) и обновить в файле устаревшие doc-комментарии про `MessageDoc` и `Role::Document` в `wrap_history_row_a11y`.
- [ ] Проверить [`scripts/check-lang.py`](scripts/check-lang.py) (`LNG-REUSE`, `UNUSED`, `DIRECT`), [`scripts/check-implicit-state.py`](scripts/check-implicit-state.py), [`scripts/check-stage-enums.py`](scripts/check-stage-enums.py), `scripts/check-file-size.sh`, `scripts/check-hotspots.sh` и остальные CI-скрипты из `AGENTS.md`:
  - новые `qll_*` добавлять только в `lang/en/*.strings` (с `…`, не `...`);
  - ставшие неиспользуемыми старые ключи Этапа 2 (`SR_MESSAGE_REPLY_TO`, `SR_FROM_ME`, `SR_MESSAGE_PLAYED`, `Q_MEDIA_A11Y_DOWNLOADED`, `Q_MEDIA_A11Y_VIA_BOT`, `Q_MISC_OPEN_LINK_PREVIEW`, `Q_MEDIA_OPEN_ALBUM_MEDIA`, `Q_MISC_OPEN_DOCUMENT`, `Q_REST_REVEAL_SPOILER`, а также `Q_MISC_OPEN` / `Q_MISC_RETRY_DOWNLOAD`, если `document.rs` заменит их на `Q_MISC_OPEN_2` / параметризованный Retry) удалить из `lang/en/`, а для удалённых `qll_*` убрать их старые строки из `lang/{ru,it,zh-hans,zh-hant}/`, иначе упадёт [`overlays_match_english`](src/lang/tests.rs) (`not in English`); при удалении `Q_MISC_OPEN` обязательно прогнать `python3 scripts/check-lang.py --update`, чтобы убрать `qll_misc_open` из [`scripts/lng-reuse-baseline.txt`](scripts/lng-reuse-baseline.txt) (иначе `LNG-REUSE-STALE`).
- [ ] Написать unit-тесты на все новые форматы Этапа 2 в `message_a11y` (включая `[click ||secret||](url)`, `[click **here**](url)`, `via @bot` без двойного `@@`, Saved Messages, `OwnPost::Incoming` в каналах, переводы на 1-подписных альбомах) и регрессионный тест: клик по текстовому спойлеру, медиа-спойлеру и «Показать больше» на свёрнутой цитате инвалидирует кэш `SliceKind::Conversation` и обновляет `ListItem.aria_label` (и `msg-par-wrap-*`).
- [ ] Обновить ожидания в [`src/message_a11y_tests.rs`](src/message_a11y_tests.rs) под новый формат 2.2; сохранить совместимость `history_a11y_tests.rs`, `a11y_replay_tests` и `agent_driver` (включая `the_forced_tree_builds_on_every_screen` в [`agent_driver_tests.rs`](src/ui/agent_driver_tests.rs)).

---

## Этап 3. Нативное поддерево `Role::Document` и инлайн-ссылки/спойлеры (`Tab`)

Цель: текст/подпись обычного сообщения и тело `RichMessage` экспортируют живое поддерево `Role::Document` при `a11y_tree_wanted(window)`, а клавиатурная навигация по инлайн-ссылкам/спойлерам (`Tab` / `Shift+Tab`) работает и со скринридером, и без него. Новую логику выносить в отдельные модули (не раздувать файлы у лимита 1000 строк).

### 3.1. Минимальный патч `third_party/gpui` (зафиксировать в `third_party/gpui/QUILL-CHANGES.md`)
- [ ] [`A11ySubtreeBuilder`](third_party/gpui/src/window/a11y.rs): запись `node_bounds`, регистрация `Action::Click` (`on_a11y_action`) для плоских синтетических узлов (с сохранением через `A11y::replay`) и опционально `url` на `Role::Link`.
- [ ] [`Window::transact`](third_party/gpui/src/window.rs): откат `self.a11y` по `prepaint_index` (исправляет `Duplicate a11y node id` при `autoscroll` в `List::prepaint_items`).
- [ ] [`A11yNodeSnapshot`](third_party/gpui/src/window/a11y.rs): добавить `level`, `row_index`, `column_index`, `row_count`, `column_count` для автотестов (или проверять через `debug_a11y_tree_json()`).

### 3.2. `Role::Document` и локальные ARIA-роли (при `self.a11y_tree_wanted(window)`)
- [ ] Вешать `Role::Document` через явную opt-in обёртку `message_document_root(("msg-doc", msg_id), ...)` **только в точках монтирования истории** (никогда в `text_at`/`rich_text_reserving` из-за общего `ElementId("msg-rich-text", ...)` в `RichMessage`/`fact_check_text`/`file_album`/опросах/расшифровках/окне перевода, и никогда на всю строку в `wrap_history_row_a11y`):
  - `MessageContent::Text`: прокинуть opt-in флаг `document_root` внутрь `message_text_block`, чтобы оборачивать **строго текстовую `line` при `has_text == true`** (оставляя `link_preview_card` снаружи и не создавая `Document` при пустом тексте);
  - подписи медиа/карточек и `MessageContent::RichMessage` (`message_rich_block`) в [`session_history_row.rs`](src/ui/history/session_history_row.rs);
  - общая подпись альбома в [`history/mod.rs`](src/ui/history/mod.rs) — строго при `captioned_count == 1` (чтобы `Role::Document` общей подписи совпадал с правилом 2.2 и Этапа 4);
  - подписи в [`file_album.rs`](src/ui/history/file_album.rs) (у каждой свой `("msg-doc", item.id)`);
  - `paid-caption` в [`paid_media.rs`](src/ui/message_media/paid_media.rs) (простой текстовый `Role::Document` без переделки `PaidCaption`).
- [ ] Нативные роли на реальных блоках:
  - [`src/ui/message_text/rich_block_element.rs`](src/ui/message_text/rich_block_element.rs): `Role::Heading` + `aria_level`, `Role::List`/`ListItem`, `Role::Table`/`Row`/`Cell` (+ `aria_row_index`/`aria_column_index` и `.aria_label(cell.clone())` на ячейках, иначе текст ячейки не попадёт в AccessKit), `Role::Group` (без `aria_expanded`, пока блок статический) на `RichBlock::Collapsible`;
  - [`src/ui/message_text/mod.rs`](src/ui/message_text/mod.rs): `Role::Blockquote` на `quote_block`, `Role::Code` на `pre_block` (не оставляя узел `Role::Code` без текста на несфокусированных строках);
  - починить кнопку Copy в `pre_block` (убрать `.invisible().group_hover(...)`, оставляющий мёртвый узел без `Tab`) и добавить fallback-якорь от bounds в [`LinkPopup`](src/ui/entity_links.rs) (вместо `window.mouse_position()` для `Phone`/`BankCard`/`DateTime`/`TonAddress`).

### 3.3. Плоские синтетические инлайн-узлы в [`SelectableRichText`](src/ui/selectable_text.rs)
- [ ] Эмитить **только на сфокусированной строке** (`row_focused && self.a11y_tree_wanted(window)`): `StaticText`, `Role::Link`, `Role::Button` (спойлер и при необходимости копируемый инлайн-код) поверх общего текстового разборщика 2.1 (при необходимости расширив его `run_range`/инлайн-кодом либо беря их из `ClickTarget`/`TextRun`):
  - пушить **дочерними к `SelectableRichText`** (сохраняет наследование `a11y_tag` для [`redact.rs`](src/agent/ui_driver/redact.rs));
  - обязательно заполнять `label` (не `value`) и экранные `node_bounds`: для многострочных диапазонов брать **самый широкий непустой `rect`** из `laid.range_rects(...)` (при равенстве — первый), а не union-bbox (центр гарантированно попадает в текст для `agent_driver` `click_element` и mouse-routing скринридеров);
  - вешать scoped-гарды по паттерну `attach_scoped_a11y_action` (`passcode.is_locked()`, `in_screen_scope`, `in_window_scope`, `history_overlay_blocked`);
  - на `msg-par-wrap-*` сфокусированной строки **заменять** дублирующий плоский `Role::Label` на `Role::Paragraph` (согласуется со схемой дерева), **не меняя `NodeId`** родительского `msg-par-wrap-*` при смене `row_focused`.

### 3.4. Клавиатурная навигация внутри текста (работает и без скринридера)
- [ ] Включить инлайн-ссылки, спойлеры и копируемый код в `Tab` / `Shift+Tab` текущей сфокусированной строки (отдельная лёгкая навигация по `ClickTarget`, с опорой на `row_focused` из `begin_history_a11y_frame`/`anchor_history_a11y_entry` с первого же кадра входа в историю):
  - визуальная подсветка/рамка вокруг активного диапазона (только при клавиатурном вводе) и активация по `Enter` / `Space` / контекстное меню по `Shift+F10`;
  - соблюдать гарды `#1800` (`PopupMenu`/`Input`, `history_overlay_blocked`); `↑`/`↓` возвращают фокус на `history_focus` и переходят к соседнему сообщению.

### 3.5. Headless AccessKit-тесты Этапа 3 (с `simulate_keystrokes("tab")`, не `window.focus_next(cx)`)
- [ ] Нет синтетических детей на несфокусированных строках, нет вложенного `Role::Document` в `RichMessage` и нет коллизий `ElementId` на `fact_check_text`/`file_album`/окне перевода.
- [ ] На сообщениях без текста/подписи (включая пустой текст + `link_preview_card` и одиночный большой/анимированный эмодзи `emoji_block.is_some()`) `Role::Document` не строится; `link-preview`, реакции, комментарии и кнопки пузыря снаружи `Role::Document`.
- [ ] При `a11y_tree_wanted(window) == false` `Role::Document` не строится, но `Tab`/`Shift+Tab` по инлайн-ссылкам/спойлерам работает с первого кадра.
- [ ] `Tab`/`Shift+Tab` проходят все контролы строки (включая инлайн-ссылки и кнопку Copy в `pre_block`) и выходят наружу, не ломая `PopupMenu`/`Input`.
- [ ] `Action::Click` по синтетической ссылке/спойлеру срабатывает (в т.ч. после `A11y::replay` кэшированного `SliceKind::Conversation`), не обходит lock screen / оверлеи и не ломает `agent_driver` (прогнать `the_forced_tree_builds_on_every_screen` в [`agent_driver_tests.rs`](src/ui/agent_driver_tests.rs)).
- [ ] `aria_label` внешнего `ListItem` и дочерний `Role::Document` не дают двойного проговаривания в NVDA / JAWS / VoiceOver.

---

## Этап 4. Дополнение для NVDA (`appModules/quill.py`)

Цель: полноценный режим обзора NVDA по тексту/подписи обычного сообщения или статье `RichMessage`.

- [ ] Зафиксировать стабильный UIA-контракт (окно Quill, строка `ListItem`, дочерний `ControlType.Document`):
  - при входе в режим обзора со строки **`ListItem` альбома** открывать `ControlType.Document` **общей подписи** (ровно 1 подпись или `PaidMedia`); если общей подписи нет (0 подписей или 2+ индивидуальных подписей в `file_album`), со строки `ListItem` режим обзора не открывается (в `file_album` кнопка файла и `ControlType.Document` его подписи — сиблинги, поэтому при входе с фокуса на файле искать соседний `Document` либо обернуть пару в группу).
- [ ] Реализовать `AppModule` + легковесный `BrowseModeTreeInterceptor`:
  - обход UIA-потомков `Document` → буфер строк + таблица диапазонов `(start, end) → (UIAElement, role, heading_level, clickable)`;
  - кастомный `TextInfo` (строки, слова, символы, выделение и копирование в буфер обмена);
  - `QuickNavItem`: `H` / `1`–`6` (заголовки), `K` (ссылки), `L` / `I` (списки), `Q` (цитаты), `T` (таблицы), `B` (кнопки), `X` (чекбоксы), `NVDA+F7` (список элементов);
  - `Enter` / `Space` → UIA `InvokePattern` (`Action::Click` в Quill); `NVDA+Space` / `Escape` → возврат в обычный список сообщений.
- [ ] Проверить на реальном Windows + NVDA (и при желании — JAWS Touch Cursor, Narrator Scan Mode).

---

## Этап 5. Опросы, чек-листы, редкие карточки, сервисные строки и расширенные реакции

Цель: добить все оставшиеся типы сообщений и контролов истории (вынесено из Этапа 2 после Этапов 3–4, чтобы ускорить доставку ядра и режима обзора).

### 5.1. Опросы (`Poll`) и чек-листы (`Checklist`)
- [ ] **`ListItem` (`src/message_a11y.rs`)**:
  - **опрос**: `{Anonymous Poll | Poll | Anonymous Quiz | Quiz}` (+ `, Final results` через `keys::POLLS_CLOSED`, если `poll.is_closed`), `{question}`, `[description]`, варианты по строке (`{text}` + тип `option.media`, если задан; **строго при `poll_shows_results(poll)`** — `, {percent}%` и статус `Chosen` / `Correct` / `Incorrect`), `[Explanation: {text}]` (**строго по `quiz_explanation(poll)`**), ограничение голосования (`vote_restriction_reason` / `members_only`), итог (`No votes` / `{count} votes` / `No answers` / `{count} answers`);
  - **чек-лист**: `Checklist: {title}, {done} of {total} done` (без `{title}`, если пустой), затем пункты по строке: `Checked, {text}` / `Not checked, {text}` (без `completion` кто/когда выполнил на `ListItem`).
- [ ] **[`src/ui/message_poll.rs`](src/ui/message_poll.rs)** (`Tab`):
  - ветвить интерактивность **строго по [`poll_answer_for_tap(poll, index).is_some()`](src/poll.rs)**, а не по `poll.can_vote()` (иначе у открытых отвеченных викторин и `!allows_revoting` «Правильный ответ» перетирается мёртвым «Vote for option N»);
  - при `Some` — `Role::CheckBox` / `Role::RadioButton` + `aria_toggled(option.is_chosen)` с текстом варианта (+ процент **только при `poll_shows_results(poll)`**, без дублирования «выбрано» в тексте);
  - при `None` — `Role::Label` **без `tab_index(0)` и без `on_click`** с текстом варианта и процентом/статусом (при `poll_shows_results(poll)`).
- [ ] **[`src/ui/message_checklist.rs`](src/ui/message_checklist.rs)** (`Tab`):
  - при `list.can_mark_tasks_as_done` — `Role::CheckBox` + `aria_toggled(done)` с текстом пункта (без «Mark … as done», чтобы не дублировать роль чекбокса);
  - при `!list.can_mark_tasks_as_done` — `Role::Label` с явным статусом.

### 5.2. `PaidMedia`, сторис, мелкие карточки, расширенные сервисные строки и спец-поля
- [ ] **`PaidMedia` и пересланные `Story`**:
  - не перехватывать карточки `is_bubble_card` (`service_row::is_service_row` их исключает, пузыри строит `session_history_row.rs` через `action_card`);
  - `PaidMedia`: заблокированное — `Paid media, {stars} Stars, {состав locked фото/видео}` + `caption`; купленное — `Paid media, {сводка фото/видео}` + `caption` (префикс `Paid media` сохранять);
  - пересланные `Story` (через [`story_card_state`](src/state/session_message_story.rs)): активная — `Story` (`keys::IN_DLG_STORY`, + `{author}`, если автор не продублирован в `Forwarded from`) + длительность (для видео-сторис) + `preview.caption` (если непустой); `StoryCardView::Loading` — `Story, Loading…`; истёкшая — `Story, This story has expired.` (`keys::FORWARDED_STORY_EXPIRED`).
- [ ] **Мелкие карточки и звонки**:
  - `Venue` → `Location, {title}, {address}`; `Location` → `Location` / `Live Location`; `Contact` → `Contact, {name}, {phone}`; `Game` → `Game` (`keys::Q_MISC_GAME`) + `{title}` + `game.text` (через разборщик 2.1, если непустой) + `game.description` (если непустой); `Invoice` → `Invoice, {title}, {currency} {amount}` (+ `Paid` через `keys::SR_MESSAGE_INVOICE_PAID` / `Test` / `description`, если есть); `Dice` → `Dice, {emoji}, {value}` при `Landed` (`keys::SR_MESSAGE_COLUMN_DICE`) и `Dice, {emoji}, rolling` при `Rolling`; `Widget` → `Widget` + `caption` с разметкой `caption_entities`;
  - `Call`: убрать дубль длительности и корректно озвучивать пропущенные/отклонённые звонки;
  - `PaymentSuccessful` и `PaymentReceived` в [`session_history_row.rs`](src/ui/history/session_history_row.rs) рендерятся **обычными пузырями** — убрать их перехват из `service_text` и озвучивать как полноценные пузыри (отправитель, время, статус, `format_payment_price` + `Q_MONEY_RECURRING`).
- [ ] **Расширенные сервисные строки и спец-поля**:
  - передавать готовый `service_text: Option<String>` из [`history_a11y_render.rs`](src/ui/history_a11y_render.rs), переиспользуя `session.service_text(message)` (`ChatTtlChanged` secret vs auto-delete, `ScreenshotTaken`), [`community_service_text`](src/ui/history/community_rows.rs), [`expired_mention_text`](src/ui/message_media/story_card.rs), текстовый хелпер для `GroupCallInvitation` из [`group_call_ui.rs`](src/ui/group_call_ui.rs) и спец-карточки в [`service_row.rs`](src/ui/service_row.rs) (`sharing_request`/`new_bot_thread` перехватываются **до** `session.service_text`, а `birthday_card`/`gift_card`/`ton_transfer` рендерятся **под** пилюлей `session.service_text`);
  - факт-чек: добавлять префикс `keys::Q_MEDIA_FACT_CHECK` (как в [`fact_check_block.rs`](src/ui/history/fact_check_block.rs)) и прогонять текст с `entities` через общий разборщик 2.1 с `first_run = rich_part_first_run(0, 0)` и `is_caption = true` (как в `fact_check_text` в [`rich_text_reserving.rs`](src/ui/message_text/rich_text_reserving.rs), чтобы ключи спойлеров и цитат совпадали с UI);
  - учитывать `self_destruct` (при `is_secret` **не** дублировать `Self-destruct` рядом с `View once`) / `auto_delete` (`keys::MANAGE_MESSAGES_TTL_MENU` = `"Auto-Delete"`, статически без тикающих секунд) и `suggested_post` (заголовок + цена + дата через `quill::local_time` без `&App`, чтобы не менять сигнатуру `history_row_a11y_name(&self, row)` + статус `Approved`/`Declined`, по формату [`suggested_post_block.rs`](src/ui/history/suggested_post_block.rs); `paid_suggested_post` в пузыре не рендерится и в `aria_label` не нужен).

### 5.3. Расширенные реакции и теги Saved Messages
- [ ] **`ListItem` (`src/message_a11y.rs`)**: добавить в компактный блок реакций `ReactionType::CustomEmoji` (резолвить fallback-эмодзи из `custom_emoji_stickers`; если стикер не загружен — `Custom emoji` / `Custom emoji {count}`), `ReactionType::Paid` (`{count} Stars`), а для тегов в Saved Messages (`are_tags == true`) — отдельный префикс `Tags:` без счётчика `1` с подстановкой пользовательского имени `SavedMessagesTag.label` (если задано).
- [ ] **[`src/ui/history/reaction_chip_row.rs`](src/ui/history/reaction_chip_row.rs)** (`Tab`): добавить `.aria_toggled(chosen.into())` **только при `!are_tags`** (по паттерну [`src/ui/reaction_strip.rs`](src/ui/reaction_strip.rs)); для тегов Saved Messages (`are_tags`) — `.aria_toggled(filtering.into())` при `my_is_premium()` (иначе без `aria_toggled`, т.к. у тегов `is_chosen` всегда `true`). На звёздном [`paid_reaction_chip.rs`](src/ui/paid_reaction_chip.rs) `aria_toggled` не ставить (клик добавляет ещё звезду).

### 5.4. Локализация и тесты Этапа 5
- [ ] Проверить `scripts/check-lang.py` (`LNG-REUSE`, `UNUSED`, `DIRECT`): переиспользовать `keys::IN_DLG_STORY`, `keys::MANAGE_MESSAGES_TTL_MENU`, `keys::Q_MISC_GAME`, `keys::SR_MESSAGE_INVOICE_PAID`, `keys::Q_MEDIA_FACT_CHECK`, `keys::POLLS_CLOSED`, `keys::SR_MESSAGE_COLUMN_DICE`, `keys::FORWARDED_STORY_EXPIRED`; новые `qll_*` добавлять только в `lang/en/*.strings` (с `…`, не `...`, для `Loading…`); ставшие неиспользуемыми ключи (`SR_CHAT_COLUMN_CLOSED`, `Q_MEDIA_VOTE_FOR_OPTION`, `Q_MEDIA_CORRECT_ANSWER`, `Q_MEDIA_MARK_AS_DONE`, `Q_MEDIA_MARK_AS_NOT_DONE`) удалить из `lang/en/`, а для удалённых `qll_*` убрать их старые строки из `lang/{ru,it,zh-hans,zh-hant}/` (`overlays_match_english`).
- [ ] Добавить unit-тесты в [`src/message_a11y_tests.rs`](src/message_a11y_tests.rs) и AccessKit-тесты на опросы, чек-листы, карточки, реакции и теги.

---

## Этап 6. Остальные части панели чата и спецрежимы (после истории)

- [ ] Порядок чтения AccessKit-дерева в Floating-режиме ([`src/ui/app_slice/floating_column.rs`](src/ui/app_slice/floating_column.rs): порядок `Tab` уже починен в `#1800`, при необходимости выровнять порядок узлов дерева).
- [ ] Плавающие угловые кнопки истории ([`src/ui/jump_buttons.rs`](src/ui/jump_buttons.rs): клавиатурный доступ к контекстному меню «Отметить всё как прочитанное» на `@`, ❤️, опросах).
- [ ] Шапка чата (`conversation-identity` с именем и статусом), `selection-bar`, `pinned-message-bar`, `player_bar`, `chat_top_bars`, `chat_search_bar`.
- [ ] Композер (`composer-field` с контекстом ответа/редактирования, `composer-note` с `Role::Label`, клавиатурный доступ к меню отправки и записи, единая семантика `ListBox` для выпадашек автодополнения) и футеры каналов/ботов.
- [ ] Спецрежимы: треды (`thread-history`), форумы и вкладки тем (`subsection_tabs`), закреплённые (`pinned_messages/view.rs`), Saved Messages sublists и остальная часть отдельного окна чата (`chat_window/body.rs` вне основной истории — история, `KeyboardHome` и `WINDOW_LAYERS` уже закрыты в `#1800`).

---

## Осознанные ограничения и возможные улучшения позже

### Что осознанно НЕ делаем в основном плане (Этапы 2–5)
- **Никакого зонтичного `MessageDoc`**: озвучивание напрямую в `message_a11y.rs` + общий текстовый разборщик + нативные роли на реальных виджетах.
- **Никакого `Role::Document` на `text_at`/`rich_text_reserving` или на всей строке** (`wrap_history_row_a11y`).
- **На `ListItem` не озвучиваем**: `Me`, название канала на постах канала, число комментариев канала, `link_preview`, `reply_markup`, начертания (`Bold`/`Italic`/`Underline`/`Strikethrough`), инлайн-код, итоги по интерактивам, `Playing`/`Paused` плеера, `Downloaded` у всех медиа/файлов, `Played` у голосовых и кружочков, разрешение `{width}×{height}` у фото/видео, имена файлов и пометку «с подписями» в сводке альбома, статус выделения (уже в `aria_selected`).
- **Без лишних UI/TDLib-переделок**: не дописываем интерактивное сворачивание `RichBlock::Collapsible`, не переделываем TDLib-парсер `PaidCaption` ради `entities`, не дробим `src/message_a11y.rs` раньше приближения к 1000 строк.

### Возможные улучшения позже
- **Навигация по плиткам альбома стрелками `←` / `→` (`HistoryRow::Album`)**: опциональный шорткат для шага только по плиткам альбома (фото/видео/файлы в [`album_tile.rs`](src/ui/history/album_tile.rs) и [`file_album.rs`](src/ui/history/file_album.rs)) с остановкой на границах альбома, без влияния на не-альбомные сообщения, `multi-select` и открытые `PopupMenu`/`Input`. Вынесено из основного плана, так как все элементы альбома уже доступны по `Tab` / `Shift+Tab` внутри сфокусированного сообщения.
