# Доступность панели чата и истории сообщений: идея и план реализации

Черновик архитектуры и пошагового плана реализации доступности истории сообщений в Quill (включая «веб-подобную» семантическую разметку сообщений и интеграцию с режимом обзора NVDA без WebView).

---

## 1. Ключевая идея

Сделать историю сообщений максимально удобной для незрячих пользователей на всех платформах и скринридерах, объединив **два уровня взаимодействия**:

1. **Обычный режим (список сообщений, `↑/↓` + `Tab`) — работает везде без плагинов**:
   - История сообщений — полноценный **`Role::List`** со строками **`Role::ListItem`** и одним основным таб-стопом (`history_focus`).
   - При навигации `↑/↓` каждый `ListItem` озвучивается целиком через `aria_label` (включая понятное, аккуратное проговаривание разметки: уровней заголовков, цитат, блоков кода с языком, скрытых спойлеров, ссылок, списков, чек-листов, опросов и альбомов).
   - **Изолированная навигация внутри текущего сообщения (`Tab` / `Shift+Tab`)**:
     - снаружи истории и на всех несфокусированных строках внутренние таб-стопы подавлены (`.skip_tab_stops(true)` в завендоренном GPUI), поэтому вход в историю с любой стороны (`Tab` из шапки или `Shift+Tab` со стороны композера / плавающих кнопок перехода) всегда попадает прямо на `history_focus` (само сообщение), а `Tab` никогда не перескакивает в соседние видимые сообщения;
     - `Tab` / `Shift+Tab` внутри истории проходят **только по интерактивным элементам текущего сфокусированного сообщения** (существующие контролы — фото/плитки альбома, файлы, аудио, реакции, кнопки бота, `link-preview`, копирование кода, fact-check — уже работают с Этапа 1 / `#1800`, плюс инлайн-ссылки и спойлеры внутри текста на Этапе 3; hover-кнопки `CornerColumn` в `Tab` не мешают), а на границе выходят наружу к видимым кнопкам перехода (`jump-to-latest`, `@`, ❤️, 📊) и композеру или назад к шапке — привычно как в Unigram;
     - **`↑` / `↓`** в любой момент (даже если фокус стоит на кнопке/фото/ссылке внутри сообщения, кроме открытых `PopupMenu`/`Input`) возвращают фокус на `history_focus` и переходят на соседний элемент списка;
     - **`Enter` / `Space` / `Shift+F10`** действуют на текущий элемент (само сообщение, разделитель даты или конкретное фото альбома / ссылку / кнопку / реакцию); `Escape` сохраняет обычное поведение `CancelSearch` (закрыть верхний слой, иначе закрыть чат).
2. **Структурированное «веб-подобное» поддерево (`Role::Document`, native-first) — для режима обзора**:
   - **Чёткая граница `Role::Document` (без дублирования контролов пузыря)**:
     - для **обычных сообщений** (`Text`, фото/видео/файл/аудио/гиф/голосовое/виджет/`PaidMedia` с подписью) в `Role::Document` попадает **только текст сообщения или текст подписи** (абзацы, цитаты, блоки кода, ссылки, спойлеры — с учётом активного перевода / AI-пересказа); если текста/подписи нет, `Role::Document` **вообще не создаётся**;
     - для **поста-статьи [`MessageContent::RichMessage`](src/telegram/envelope/message_content.rs)** в `Role::Document` попадает **весь пост целиком** из его [`RichBlock`](src/rich/mod.rs) (`Heading` + `aria_level`, `Paragraph`, `List`/`ListItem`, `Table`/`Row`/`Cell`, `Collapsible`, встроенные `Photo`/`Video`/`Document`, `ButtonRow`, `Divider`);
     - внешний обвес пузыря (реакции, кнопка комментариев, `reply_markup` кнопки бота, кнопки скачивания/плеера, превью ссылки, отправитель/время, hover-кнопки) **не** дублируется в `Role::Document` — они остаются обычными `Tab`-контролами строки.
   - Для **NVDA (Windows)** пишется небольшое дополнение (`appModules/quill.py`) с `BrowseModeTreeInterceptor`, которое позволяет перевести фокус в **режим обзора только по тексту / статье выбранного сообщения** — как в браузере (`↑/↓` по строкам, `Ctrl+←/→` по словам, `H`/`1`–`6`, `K`, `L`/`I`, `Q`, `T`, `B`, `NVDA+F7`, `Enter` по ссылкам и кнопкам), без использования WebView/Electron.
   - Та же самая структура одновременно улучшает работу без плагинов в **JAWS** (Touch Cursor + опционально скрипт с Virtual Viewer), **Windows Narrator** (Scan Mode), **macOS VoiceOver** (`VO+Shift+Down`) и **Linux Orca**.

### Разделение ответственности без лишних прослоек (native-first)
Вместо громоздкого «зонтичного» промежуточного `MessageDoc`, дублирующего `MessageContent` / `HistoryRow` / `RichBlock`, используем 4 чётких слоя поверх родных структур Quill:
1. **[`src/message_a11y.rs`](src/message_a11y.rs)** — единое место для озвучивания сообщений целиком (`aria_label` при `↑/↓`), напрямую читающее родные типы (`HistoryMessage`, срез альбома, `RichBlock`, `Poll`, `Checklist`); дробить на подмодули `src/message_a11y/` только при приближении к лимиту 1000 не-тестовых строк (сейчас 478 строк).
2. **Один маленький общий разборщик форматированного текста** поверх уже готового [`quill::text::styled_runs`](src/text/mod.rs) (блоки `Paragraph`, `BlockQuote`, `CodeBlock { language }` + инлайн-фрагменты со ссылками, скрытыми спойлерами с единой схемой ключей `TextRun`-индекс + `RichPart::first_run` / `spoiler_fx::media_key` и fallback custom emoji) — его используют и `message_a11y` (Этап 2), и [`paragraph_text`](src/ui/message_text/paragraph.rs) / [`inline_paragraph`](src/ui/message_text/rich_text_reserving.rs) (фикс утечки спойлеров и `EMOJI_PLACEHOLDER`), и [`SelectableRichText`](src/ui/selectable_text.rs) (инлайн-ссылки/спойлеры на Этапе 3).
3. **Явная opt-in обёртка `message_document_root(("msg-doc", msg_id), ...)` только в точках монтирования текста/подписи и тела `RichMessage` в истории** ([`session_history_row.rs`](src/ui/history/session_history_row.rs), [`history/mod.rs`](src/ui/history/mod.rs), [`file_album.rs`](src/ui/history/file_album.rs)) — **не** внутри низкоуровневого `text_at` / `rich_text_reserving` (иначе коллизия `ElementId("msg-rich-text", ...)` в `RichMessage`/`fact_check_text`/`file_album` и ложные `Document` в опросах/расшифровках/окне перевода) и **не** на всей строке в `wrap_history_row_a11y` (чтобы реакции, комментарии, кнопки бота и медиа-контролы оставались снаружи `Role::Document`).
4. **Локальные ARIA-роли на реальных виджетах** (`Heading` + `aria_level`, `Blockquote`, `Code`, `List`, `Table`, `CheckBox`, `RadioButton`, `Button`) + **плоские синтетические дети** точечно только внутри [`SelectableRichText`](src/ui/selectable_text.rs) для инлайн-ссылок/спойлеров с их реальными экранными координатами (`laid.range_rects(...)`).

### Производительность (нулевой оверхед без скринридера)
- Озвучивание `history_row_a11y_name`, нативные роли текста/блоков и синтетические дети гейтятся по единому `self.a11y_tree_wanted(window)` (активная доступность окна `window.is_a11y_active()` или форсинг `set_a11y_forced(true)` в тестах). Когда скринридер / AT не запущены, лишних аллокаций и синтетического дерева нет.
- Дешёвые нативные роли (`Role::Document`, `Heading`, `Blockquote`, `Code`, `Table`) на уже существующих GPUI-блоках можно выставлять на всех видимых строках при `a11y_tree_wanted(window)` (предсказуемо для виртуального курсора VoiceOver/NVDA).
- Тяжёлые **синтетические инлайн-узлы `SelectableRichText`** (`laid.range_rects(...)` + action listeners) строятся **только для текущей сфокусированной строки** (`row_focused && self.a11y_tree_wanted(window)`), чтобы не раздувать AccessKit-дерево на 20–30 видимых сообщениях.
- При этом **клавиатурная навигация** по контролам сообщения и инлайн-ссылкам/спойлерам (`Tab` / `Shift+Tab`) работает **и с выключенным скринридером**: вычисляется на лету только для одного текущего сфокусированного сообщения и только пока фокус в истории (нулевой оверхед при работе мышью и скролле).

---

## 2. Иерархия AccessKit-дерева

```text
Role::List ("История сообщений, <название чата>")        ← history_focus (tab_stop: true)
 ├── Role::ListItem ("Сегодня", posinset/setsize)         ← разделитель даты (Action::Click → календарь)
 ├── Role::ListItem ("Непрочитанные сообщения", ...)      ← unread-divider
 ├── Role::ListItem (id, aria_label, posinset/setsize)    ← обычная видимая строка (skip_tab_stops: true)
 └── Role::ListItem (id, aria_label, active_descendant)   ← сфокусированная строка (внутр. таб-стопы активны)
      ├── Role::Document                                  ← только текст/подпись ИЛИ всё тело RichMessage
      │    ├── Role::Heading (aria_level = 1..6)          ← нативный RichBlock::Heading
      │    ├── Role::Paragraph                            ← msg-par-wrap-* (на фокус. строке — с плоскими
      │    │    ├── StaticText                            │  синтетическими детьми SelectableRichText:
      │    │    ├── Role::Link (Action::Click, bounds)    │  ссылки и спойлеры с реальными range_rects)
      │    │    └── Role::Button (spoiler, Action::Click) │
      │    ├── Role::Blockquote / Role::Code              ← нативные quote_block / pre_block
      │    ├── Role::List → Role::ListItem                ← нативный RichBlock::List
      │    ├── Role::Table → Role::Row → Role::Cell       ← нативный RichBlock::Table
      │    └── Collapsible / медиа / ButtonRow статьи     ← только внутри RichMessage
      └── Контролы пузыря снаружи Role::Document (Tab):   ← плитки альбома, файлы/аудио, link-preview,
          опрос, чек-лист, кнопки бота (reply_markup),      кнопка комментариев, реакции
```

Почему именно `Role::List` + `Role::ListItem` → нативный `Role::Document`:
- `Role::ListItem` (в отличие от `ListBoxOption`, который в `accesskit_macos` мапится в `AXStaticText` и по ARIA не допускает интерактивных детей) корректно содержит вложенную структуру на Windows (`UIA_ListItemControlTypeId`), macOS (`AXGroup`) и Linux (`AtspiRole::ListItem`).
- В обычном режиме нет лишнего «не выделено» на каждом сообщении; состояние выделения (`aria_selected`) выставляется только в режиме multi-select.
- Нативный `Role::Document` чётко отделяет текст/статью от списков внутри сообщения и от внешнего обвеса пузыря (реакций/комментариев/кнопок), не дублирует существующие GPUI-элементы и служит однозначной точкой входа для NVDA-плагина.

---

## 3. Подтверждённые ограничения стека (учитывать в реализации)

Проверено по исходникам завендоренного `third_party/gpui` и крейтов AccessKit в `Cargo.lock`:

1. **`third_party/gpui`**:
   - В [`third_party/gpui/src/elements/div.rs`](third_party/gpui/src/elements/div.rs) уже есть `.role(...)`, `.aria_level(...)`, `.aria_position_in_set(...)`, `.aria_size_of_set(...)`, `.aria_row_index/column_index/row_count/column_count(...)`, `.aria_expanded(...)`, `.aria_toggled(...)`, `.on_a11y_action(...)`. При этом сеттеров `aria_disabled` / `aria_read_only` на `Div` сейчас нет — поэтому на Этапе 2 неинтерактивные пункты чек-листа (`!can_mark_tasks_as_done`) используют `Role::Label` с явным статусом без правок GPUI.
   - [`A11ySubtreeBuilder`](third_party/gpui/src/window/a11y.rs) сейчас пушит плоские листья (`push_child` → `push_leaf`) без записи `node_bounds` и без регистрации `on_a11y_action`. При native-first подходе вложенные синтетические контейнеры в `A11ySubtreeBuilder` не обязательны (все контейнеры — реальные GPUI-элементы), но для инлайн-ссылок/спойлеров внутри `SelectableRichText` потребуется запись `node_bounds` и привязка `Action::Click` к синтетическому `NodeId` (с сохранением через `A11y::replay`), плюс опционально `url` на узле `Role::Link` (для AT-SPI `Hyperlink`).
   - **[`Window::transact`](third_party/gpui/src/window.rs)** (используется в `List::prepaint_items` при `autoscroll`) сейчас **не откатывает `self.a11y`** — при повторном `prepaint` той же строки это бьёт в `debug_assert!("Duplicate a11y node id")`. Нужно добавить откат `self.a11y` в `transact` на Этапе 3.
   - [`A11yNodeSnapshot`](third_party/gpui/src/window/a11y.rs) сейчас не содержит `level`, `row_index`, `column_index`, `row_count`, `column_count` — для автотестов заголовков и таблиц на Этапе 3 добавить эти поля в snapshot (или проверять через `debug_a11y_tree_json()`).
2. **`accesskit_windows 0.35.2`**:
   - Отлично мапит роли `Document`, `Heading` (+ `UIA_LevelPropertyId` и `AriaProperties="level=..."`), `Link` (+ `InvokePattern`), `List`/`ListItem`, `Blockquote`, `Code`, `Table`/`Cell`.
   - **Не выставляет `UIA_HeadingLevelPropertyId`** (может потребоваться мелкий апстрим-фикс в AccessKit для клавиши `H` в Narrator Scan Mode).
   - **Не поддерживает embedded objects в `ITextProvider`**: `GetChildren()` возвращает пустой массив, `RangeFromChild()` возвращает `E_NOTIMPL`, `GetEnclosingElement()` всегда возвращает корень `Document`, нет `ITextChildProvider` и `ITableProvider`.
   - **Следствие**: в NVDA-плагине используем **Вариант A** — собственный легковесный `BrowseModeTreeInterceptor` поверх обхода UIA-поддерева потомков `Document` (без форка `accesskit_windows` и без зависимости от `ITextProvider::RangeFromChild`).
3. **`accesskit_macos 0.27.3` и `accesskit_atspi_common 0.21.1`**:
   - На macOS в `accesskit_macos` есть апстрим-баг: `Role::Heading` отдаёт `"Heading"` вместо `"AXHeading"` и не пробрасывает `level` в `AXValue`; у `Table` нет `AXRows`/`AXColumns`.
   - На Linux в `accesskit_atspi_common` роли (`Heading`, `Link`, `List`, `BlockQuote`, `Table`, `DocumentFrame`, `DocumentWeb`) мапятся хорошо, но нет `Interface::Hypertext`, в `attributes()` не передаётся `"level"`, нет `Interface::Table`/`TableCell`, а `Interface::Document` выставляется только на `Role::RootWebArea`/`PdfRoot` (не на `Role::Document`).
   - Эти пробелы решаются на уровне самого AccessKit (не блокируют нашу архитектуру; 3 мелких фикса уровней заголовков — хорошие кандидаты на PR в upstream AccessKit).

---

## 4. Пошаговый план реализации

### Этап 1. Каркас списка, Tab-фокус и навигация по истории — ✅ выполнено в PR #1800 (`09b454bf`)
Влито в `main`. Что фактически в кодовой базе и на что опираются Этапы 2–5:

- **Список, фокус и порядок `Tab`**:
  - `history_focus` (`tab_stop(true)`) и `Role::List` висят прямо на `viewport` через [`MessageScroller::with_viewport`](third_party/gpui-component/src/message_scroller.rs) (`pinned_messages/view.rs` сохранил `Role::Log`); `jump-to-latest`, угловые кнопки (`@`, ❤️, 📊), декоративная `floating-date-pill` и кнопка `Retry` — соседи снаружи `Role::List`.
  - Строгий `Role::List → Role::ListItem` с 1-based `aria_position_in_set`/`aria_size_of_set` (`HistoryA11yPositions`, предвычисляется раз на кадр) единообразно для сообщений (`("history-a11y-row", id)`), инлайновых разделителей дат (`("history-a11y-day", day_number)` по `civil.day_number()`, `Enter`/`Space`/`Action::Click` → календарь) и плашки «Непрочитанные сообщения» (`unread-divider`); единые плейсхолдеры `history_placeholder_list` / `history_placeholder_list_inline`.
  - Порядок `Tab` в Floating (`Sidebar → Header → History → Composer → InfoPanel`) сделан через stateless `div().tab_group().tab_index(...)` в [`floating_column.rs`](src/ui/app_slice/floating_column.rs) и [`shell_layout/view.rs`](src/ui/shell_layout/view.rs) (только в Floating, Classic не затронут); `KeyboardHome` подключён в главном окне и в [`ChatWindowView`](src/ui/chat_window/view.rs) (кэширует `composer_focus` и `history_focus` рядом с `images` — без конфликта со `swap_slot`).
- **Изоляция таб-стопов и мышь**:
  - В [`third_party/gpui/src/tab_stop.rs`](third_party/gpui/src/tab_stop.rs) и [`third_party/gpui/src/elements/div.rs`](third_party/gpui/src/elements/div.rs) добавлены `TabStopMap::{begin_skip, end_skip}`, `TabStopOperation::{SkipStart, SkipEnd}` (с поддержкой `replay` для кэшированных вьюх) и `InteractiveElement::skip_tab_stops(bool)` (без отдельного `Window::with_skip_tab_stops`; задокументировано в `third_party/gpui/QUILL-CHANGES.md`).
  - Внутренние таб-стопы строки открыты только при `row_focused && history_focus.contains_focused(window, cx)`. Hover-кнопки в [`src/ui/history/corner_column.rs`](src/ui/history/corner_column.rs) (`CornerColumn` / `untabbed`, переехавшие из `row_hover.rs` в `#1799`) всегда с `.skip_tab_stops(true)`.
  - Тихое якорение `chat_ui.focus` по строго ЛКМ (`MouseButton::Left`, без показа фокус-кольца); клавиатурное фокус-кольцо через [`pressable::focus_ring`](src/ui/pressable.rs) (скрывается при multi-select).
- **Клавиатура, контекстное меню, AccessKit и multi-select**:
  - `↑`/`↓`/`PgUp`/`PgDn`/`Home`/`End` (с возвратом фокуса с внутренних контролов и посадкой `RowTop` ниже floating header pill в [`landing.rs`](src/ui/conversation/landing.rs)), AccessKit `Action::Focus`/`ScrollIntoView` под гардом `HISTORY_OPEN_LAYERS` в [`esc_stack.rs`](src/ui/esc_stack.rs) + `!passcode.is_locked()`, `Shift+F10` контекстное меню + пункт «Пересказать пост» / «Показать оригинал» (`order::SUMMARIZE = 52`, `summary_menu_row` в [`summary_ui.rs`](src/ui/summary_ui.rs)).
  - В режиме multi-select `↑`/`↓` остаются на выделяемых строках (пропуская даты/плашку), на `Role::ListItem` выставляется `aria_selected` (для альбомов — `true`, когда выделены все сообщения группы).
- **Швы и инварианты из `#1800` (обязательно учитывать на Этапах 2–3)**:
  - Рендер-часть вынесена в новый файл [`src/ui/history_a11y_render.rs`](src/ui/history_a11y_render.rs) (~590 строк); файлы у лимита CI 1000 строк: [`history_a11y.rs`](src/ui/history_a11y.rs) (997 prod-строк), [`history_message_list.rs`](src/ui/conversation/history_message_list.rs) (991), [`session_history_row.rs`](src/ui/history/session_history_row.rs) (970), [`rich_text_reserving.rs`](src/ui/message_text/rich_text_reserving.rs) (969) — новый код и хелперы сразу выносить в отдельные подмодули, не дописывая их в эти файлы.
  - **Шов Этапа 2**: `history_row_a11y_name(row)` в [`src/ui/history_a11y_render.rs`](src/ui/history_a11y_render.rs) (вызывается только при `self.a11y_tree_wanted(window)`).
  - **Шов Этапа 3**: `row_focused` из `history_a11y_row_focus`, явная opt-in обёртка `message_document_root(("msg-doc", msg_id), ...)` в точках монтирования тела/подписи в истории ([`session_history_row.rs`](src/ui/history/session_history_row.rs), [`history/mod.rs`](src/ui/history/mod.rs), [`file_album.rs`](src/ui/history/file_album.rs)) и [`SelectableRichText`](src/ui/selectable_text.rs).
  - **Первый кадр фокуса (`anchor_history_a11y_entry`)**: `begin_history_a11y_frame` подхватывает стартовый элемент в первом же кадре фокуса (чтобы быстрый второй `Tab` попадал на контролы строки до отложенного `history_a11y_focus_sync`), не трогая уже валидный курсор и не сбивая `selection_anchor` (в неактивном окне `HistoryFocus` остаётся `Away`).
  - **Гард `PopupMenu` / `Input`**: `history_a11y_key` возвращает `Some(false)` при `Self::focus_is_within(window, &["PopupMenu", "Input"])`, а `history_overlay_blocked` учитывает открытый `PopupMenu` — все новые обработчики Этапа 3 обязаны соблюдать этот гард.
  - **Тесты**: `window.focus_next(cx)` не переводит input modality в `Keyboard` (в отличие от реального `simulate_keystrokes("tab")`).

### Этап 2. Озвучивание всех типов сообщений (`src/message_a11y.rs`), общий разборщик текста и фикс утечки спойлеров
Цель: полноценное, локализованное и точное озвучивание всех типов сообщений и их разметки при `↑/↓` без лишней промежуточной прослойки, с закрытием реальных багов UI, медиа-контролов и утечки скрытых спойлеров.

- [ ] Развивать [`src/message_a11y.rs`](src/message_a11y.rs) как чистый библиотечный модуль без UI-зависимостей (сейчас 478 строк — **не дробить заранее**, выносить в подмодули `src/message_a11y/` только при приближении к лимиту 1000 не-тестовых строк; соблюдать `check-hotspots.sh` ≤ 30 веток `match` и `#![deny(clippy::indexing_slicing)]`) и сделать **один маленький общий разборщик форматированного текста** (в новом модуле, не в переполненном `rich_text_reserving.rs`) поверх [`quill::text::styled_runs`](src/text/mod.rs):
  - блочные фрагменты (`Paragraph`, `BlockQuote`, `CodeBlock { language }`) и инлайн-фрагменты (обычный текст, ссылки `LinkTarget`, скрытые/раскрытые спойлеры, fallback-текст для custom emoji);
  - **единая схема ключей спойлеров с [`Revealed`](src/ui/message_text/revealed.rs)**: текстовые спойлеры индексируются по номеру `TextRun` из `styled_runs` `(chat_id, msg_id, first_run + offset, is_caption)` со сдвигом `RichPart::first_run` для `RichMessage` и `fact_check_text`, а медиа-спойлеры — через [`spoiler_fx::media_key`](src/ui/spoiler_fx.rs) (`u64::MAX, false`); соседние скрытые спойлер-раны схлопывать в один токен `SR_MESSAGE_SPOILER`, чтобы скринридер не повторял «спойлер, спойлер»;
  - этот же разборщик используют и `message_a11y` (Этап 2), и [`paragraph_text`](src/ui/message_text/paragraph.rs) / [`inline_paragraph`](src/ui/message_text/rich_text_reserving.rs) (фикс утечки спойлеров и эмодзи), и [`SelectableRichText`](src/ui/selectable_text.rs) (Этап 3).
- [ ] **Сразу починить реальные баги и расхождения с UI на `main`**:
  - **Двойной баг [`paragraph_text`](src/ui/message_text/paragraph.rs) / [`inline_paragraph`](src/ui/message_text/rich_text_reserving.rs)**: сейчас в `Role::Label` одновременно утекают скрытые спойлеры и попадают символы `\u{2003}` (`EMOJI_PLACEHOLDER`) вместо custom emoji и спрайтовых plain emoji (подмена происходит до `let label = text.clone()`). Просто удалить `Role::Label` на Этапе 2 нельзя (на него завязаны `agent_driver` и экраны вне истории) — собирать чистый `accessible_label` в `paragraph_text` через общий разборщик и опускать `Role::Label`, если он пустой.
  - **`effective_content`**: учитывать ephemeral-сообщения ботов через `effective_content(&message.content, message.ephemeral.as_ref())` (как в [`session_history_row.rs`](src/ui/history/session_history_row.rs)), а не сырой `&message.content`.
  - **Канальные посты и Saved Messages**: в [`history_a11y_render.rs`](src/ui/history_a11y_render.rs) учитывать `chrome.outgoing` / `saved_chrome`, чтобы на постах канала без галочек не звучало «Not seen / From me»; **не** дублировать статус выделения в `aria_label` (`aria_selected` уже стоит на `Role::ListItem`).
  - **Сервисные строки и пересланные сторис**: передавать готовый `service_text: Option<String>` из [`history_a11y_render.rs`](src/ui/history_a11y_render.rs), переиспользуя те же хелперы, что и `session_history_row` ([`community_service_text`](src/ui/history/community_rows.rs), `ChatTtlChanged` с различием secret chat vs auto-delete, `ScreenshotTaken`, `GroupCallInvitation`, `Payment*`, [`expired_mention_text`](src/ui/message_media/story_card.rs)); не перехватывать карточки `is_bubble_card` (`PaidMedia` и пересланные `Story` — [`service_row.rs`](src/ui/service_row.rs) рисует их как пузыри); для пересланных `Story` учитывать [`story_card_state`](src/state/session_message_story.rs) (включая истёкшие сторис).
  - **Переводы и AI-пересказ** ([`rows_cache.rs`](src/ui/conversation/rows_cache.rs), [`translate_bar_view.rs`](src/ui/translate_ui/translate_bar_view.rs), [`summary_ui.rs`](src/ui/summary_ui.rs)): [`apply_chat_translation`](src/ui/translate_ui/translate_bar_view.rs) уже подменяет `message.content` до построения `HistoryRow` (не подменять второй раз!), а `topic_rows_input`, `thread_rows_input` и `saved_rows_input` передают `translated: None` — индикация «Переведено» / «Пересказ» должна совпадать ровно с условиями `main_rows_input` + `apply_chat_translation`, чтобы не врать в топиках, тредах и «Избранном».
  - **Прочие расхождения с UI**:
    - агрегация метаданных альбома: отправитель, заголовки, время, статус доставки, подпись канала и просмотры — с первого элемента, реакции — с [`album_reactions_owner`](src/ui/history/reaction_chip_row.rs), закреп и редактирование — с любого элемента, общая подпись — через `.rev().find(has_caption)`;
    - `Call`: убрать дубль длительности и корректно озвучивать пропущенные/отклонённые звонки;
    - медиа-спойлеры (`Photo`/`Video`/`Animation` через [`spoiler_fx::media_key`](src/ui/spoiler_fx.rs)) и view-once `is_secret`;
    - транскрипции голосовых/кружков: проверять `!transcript_closed` и учитывать `TranscriptView::Cleaned` (в т.ч. `TranscriptFixStage::Fixed`);
    - передавать в `message_a11y` расширенный статус файла (включая состояние ошибки `Failed`, а не только локальный `ParsedFile`);
    - заголовок/сайт на кнопке [`link_preview_card`](src/ui/message_text/rich_text_reserving.rs) (вместо общего «Open link preview»).
- [ ] Закрыть пробелы озвучивания и починить медиа/интерактивные контролы по утверждённым правилам:
  - **`MessageContent::RichMessage` (`RichBlock` + `!is_full`) и `FormattedText` (`entities`)**:
    - в `aria_label` при `↑/↓` **объявлять структурные блоки** (включая **уровень заголовков** `1..6`, цитаты, блоки кода с языком, нераскрытые спойлеры без зачитывания скрытого текста, списки, таблицы) и **ссылки** в тексте;
    - **не** объявлять **инлайн-код** и **не** добавлять итог по интерактивам в конце (вроде «2 ссылки, 3 кнопки»).
  - **Одиночные вложения и альбомы (`HistoryRow::Album` и `PaidMedia`)**:
    - **одиночное сообщение** (1 файл, 1 аудио, 1 фото, 1 видео, 1 голосовое) — сразу озвучивается целиком на `ListItem`;
    - **альбом (2+ элементов)** на `ListItem` при `↑/↓` — компактная сводка (как идея в Unigram): при наличии ровно 1 общей подписи (или у `PaidMedia` с подписью) — `3 фото, <общая подпись>` / `3 файла, <общая подпись>` / `4 аудиофайла, <общая подпись>` (выбор общей подписи синхронизировать с визуальным пузырём `.rev().find(has_caption)` в [`src/ui/history/mod.rs`](src/ui/history/mod.rs)); без общей подписи (0 подписей или 2+ индивидуальных) — только сводка (`3 фото, 1 видео` / `3 файла` / `4 аудиофайла`, без списка имён файлов и без пометки «с подписями»);
    - **элементы внутри альбома и медиа-контролы (`Tab`)**:
      - [`src/ui/history/album_tile.rs`](src/ui/history/album_tile.rs): **не** брать позицию плитки из `item_offset` (для обычных альбомов он всегда `0`, а индексом служит только у `PaidMedia`) — передать явные `(position, total)` и озвучивать `Тип N из M, [длительность/спойлер], [личная подпись элемента в конце]` (у `PaidMedia` общую подпись на плитках не дублировать); прокидывать контекстный `aria_label` в [`spoiler_cover`](src/ui/message_media/surfaces.rs) и убрать `Role::Button`/`tab_index` у `MediaCover::Fading`, чтобы на 200 мс не возникала кнопка внутри кнопки;
      - [`src/ui/message_media/document.rs`](src/ui/message_media/document.rs) и [`src/ui/message_media/document_thumbed.rs`](src/ui/message_media/document_thumbed.rs) (документы с миниатюрой, куда делегирует `document_chip`) + [`src/ui/history/file_album.rs`](src/ui/history/file_album.rs): убрать двойной tab-стоп `doc-disc` + `doc-chip-name` и ложное «Open document …» на нескачанном файле — перенести имя файла (и в альбоме `N из M` + размер + личную подпись в конце) на `doc-disc`, добавить имя файла во вторичные кнопки (`doc-action`/`doc-quick-look`/`doc-pause`, без дублирования подписи), а с `doc-chip-name` снять `Role::Button` и `tab_index(0)`, сохранив клик мышью;
      - [`src/ui/message_media/audio.rs`](src/ui/message_media/audio.rs): добавить название/исполнителя (и в альбоме `N из M` + личную подпись в конце) в `audio-play` и уточнить метку `voice-play`.
  - **Опросы и чек-листы**:
    - на `ListItem` при `↑/↓` озвучивать **вместе с вариантами/пунктами**: у опроса — тип (анонимный/публичный/викторина/закрытый), вопрос, варианты (с процентами, отметкой выбранного и правильного ответа / пояснением викторины, если открыто) и число голосов; у чек-листа — заголовок, счётчик выполненных и пункты со статусом (выполнено / не выполнено);
    - в [`src/ui/message_poll.rs`](src/ui/message_poll.rs) ветвить интерактивность (`Role::CheckBox`/`Role::RadioButton` + `aria_toggled` против `Role::Label`) **строго по [`poll_answer_for_tap(poll, index).is_some()`](src/poll.rs)**, а не по `poll.can_vote()` (иначе у открытых отвеченных викторин и `!allows_revoting` «Правильный ответ» перетирается мёртвым «Vote for option N»), заменив `"Vote for option 1"` на текст варианта + процент/выбор;
    - в [`src/ui/message_checklist.rs`](src/ui/message_checklist.rs) при `list.can_mark_tasks_as_done` — `Role::CheckBox` + `aria_toggled(done)` с текстом пункта, а при `!list.can_mark_tasks_as_done` — `Role::Label` с явным статусом (в вендорном GPUI пока нет `aria_disabled`/`aria_read_only`).
  - **Прочее**: кнопки бота (`reply_markup`), число комментариев канала, платные медиа (время сообщения уже форматируется через `message_time_hhmm` с учётом `ClockStyle`).
- [ ] Подключить обновлённое озвучивание в шов `history_row_a11y_name(row)` в [`src/ui/history_a11y_render.rs`](src/ui/history_a11y_render.rs), соблюдая `scripts/check-lang.py` (переиспользовать существующие `lng_*` в `lang/en/...`, не дублировать текст в новых `qll_*`); добавить unit-тесты и тест, проверяющий, что клик по спойлеру реально инвалидирует кэш `AppSlice::Conversation` и обновляет `aria_label` строки; сохранить совместимость `message_a11y_tests.rs`, `history_a11y_tests.rs`, `a11y_replay_tests` и `agent_driver`.

### Этап 3. Нативное поддерево `Role::Document` и инлайн-ссылки/спойлеры (`Tab`)
Цель: текст/подпись обычного сообщения и тело статьи `RichMessage` экспортируют живую веб-подобную структуру `Role::Document` без дублирования существующих элементов (при `self.a11y_tree_wanted(window)`), а клавиатурная навигация по инлайн-ссылкам и спойлерам (`Tab` / `Shift+Tab`) работает **как со скринридером, так и без него**. Новую логику выносить в отдельные модули (не раздувать `history_a11y.rs`, `history_message_list.rs`, `session_history_row.rs`, `rich_text_reserving.rs`).

- [ ] Минимальный патч в завендоренном `third_party/gpui` (зафиксировать в `third_party/gpui/QUILL-CHANGES.md`):
  - в [`A11ySubtreeBuilder`](third_party/gpui/src/window/a11y.rs) добавить запись `node_bounds` и регистрацию `Action::Click` (`on_a11y_action`) для плоских синтетических узлов (с сохранением через `A11y::replay`), плюс при желании `url` на `Role::Link` (вложенные синтетические контейнеры при native-first не требуются);
  - в [`Window::transact`](third_party/gpui/src/window.rs) добавить откат `self.a11y` по `prepaint_index`, чтобы повторный `List::prepaint_items` (autoscroll) не бил в `Duplicate a11y node id`;
  - расширить [`A11yNodeSnapshot`](third_party/gpui/src/window/a11y.rs) полями `level`, `row_index`, `column_index`, `row_count`, `column_count` для автотестов (или проверять через `debug_a11y_tree_json()`).
- [ ] Нативный `Role::Document` и локальные ARIA-роли (при `self.a11y_tree_wanted(window)`, без дублирования реальных виджетов):
  - вешать `Role::Document` **не** на низкоуровневый `text_at` / `rich_text_reserving` (общий `ElementId("msg-rich-text", ...)` в `RichMessage`/`fact_check_text`/`file_album`/опросах/расшифровках/окне перевода → паника `Duplicate a11y node id` и ложные `Document`) и **не** на всю строку в `wrap_history_row_a11y`, а через маленькую явную opt-in обёртку `message_document_root(("msg-doc", msg_id), ...)` **только в точках монтирования тела/подписи сообщения в истории**: `MessageContent::Text` (`message_text_block`), подписи медиа/карточек и `MessageContent::RichMessage` (`message_rich_block`) в [`session_history_row.rs`](src/ui/history/session_history_row.rs), общая подпись альбома в [`history/mod.rs`](src/ui/history/mod.rs) и подписи в [`file_album.rs`](src/ui/history/file_album.rs) (каждый элемент со своим уникальным `item.id`); если текста нет — `Role::Document` не создаётся, внутри `RichMessage` нет вложенного второго `Role::Document`, а внешний обвес пузыря (реакции, комментарии, `reply_markup`, медиа-контролы, `link-preview`) остаётся снаружи `Role::Document`;
  - повесить нативные роли на существующие блоки: `Role::Heading` + `aria_level`, `Role::List`/`ListItem`, `Role::Table`/`Row`/`Cell` (+ `aria_row_index`/`aria_column_index`), `Collapsible` в [`src/ui/message_text/rich_block_element.rs`](src/ui/message_text/rich_block_element.rs); `Role::Blockquote` на `quote_block` и `Role::Code` на `pre_block` в [`src/ui/message_text/mod.rs`](src/ui/message_text/mod.rs);
  - починить кнопку Copy в [`pre_block`](src/ui/message_text/mod.rs) (сейчас `.invisible().group_hover(...)` пропускает `paint` и оставляет мёртвый узел в AccessKit без `Tab`) и добавить fallback-якорь от bounds в [`LinkPopup`](src/ui/entity_links.rs) (вместо `window.mouse_position()` для `Phone`/`BankCard`/`DateTime`/`TonAddress`);
  - внутри [`SelectableRichText`](src/ui/selectable_text.rs) (только для **сфокусированной строки** `row_focused && self.a11y_tree_wanted(window)`) эмитить плоских синтетических детей (`StaticText`, `Role::Link`, `Role::Button` для спойлера) из того же общего текстового разборщика с реальными экранными координатами `laid.range_rects(...)` и scoped-гардами по паттерну `attach_scoped_a11y_action` (`passcode.is_locked()`, `in_screen_scope`, `in_window_scope`, `history_overlay_blocked`), убирая дублирующий плоский `Role::Label` на `msg-par-wrap-*` этой строки (проверить совместимость `agent_driver`).
- [ ] Расширить клавиатурную навигацию внутри текущего сообщения (**работает и с выключенным скринридером**, вычисляется только для одного сфокусированного сообщения, с опорой на `row_focused` из `begin_history_a11y_frame` / `anchor_history_a11y_entry`, чтобы работала с первого же кадра входа в историю):
  - **инлайн-ссылки, спойлеры и копируемый код в тексте**: включить в порядок `Tab` / `Shift+Tab` текущего сообщения (отдельная лёгкая клавиатурная навигация по `ClickTarget` сфокусированной строки, независимо от синтетических a11y-узлов), с визуальной подсветкой/рамкой вокруг активного текстового диапазона и активацией по `Enter` / `Space`;
  - **обязательные гарды из `#1800`**: не перехватывать клавиши, когда `Self::focus_is_within(window, &["PopupMenu", "Input"])` или `self.history_overlay_blocked(window, cx)`;
  - **`↑` / `↓`**: в любой момент (кроме `PopupMenu`/`Input`) возвращают фокус на `history_focus` и переходят на соседнее сообщение;
  - **`Enter` / `Space` / `Shift+F10`**: активация / контекстное меню текущего активного элемента (самого сообщения, конкретной плитки альбома, инлайн-ссылки, спойлера или кнопки).
- [ ] Проверить в headless AccessKit-тестах (для проверки клавиатурной модальности использовать реальный `simulate_keystrokes("tab")`, а не `window.focus_next(cx)`), что:
  - синтетические дети `SelectableRichText` не строятся на несфокусированных строках, а в `RichMessage` нет вложенного `Role::Document` внутри `Role::Document` и нет коллизий `ElementId` на `fact_check_text` / `file_album` / окне перевода;
  - на сообщениях без текста/подписи `Role::Document` не строится, а реакции/комментарии/кнопки пузыря лежат снаружи `Role::Document`;
  - при `a11y_tree_wanted(window) == false` поддерево `Role::Document` не строится, но клавиатурная навигация по инлайн-ссылкам/спойлерам (`Tab` / `Shift+Tab`) продолжает работать (в том числе с первого кадра после входа в историю);
  - `Tab`/`Shift+Tab` проходят все интерактивные элементы текущего сообщения (включая инлайн-ссылки и кнопку Copy в `pre_block`) и выходят наружу, не ломая открытые `PopupMenu`/`Input` внутри строки;
  - `Action::Click` по синтетической ссылке/спойлеру внутри `Role::Document` срабатывает (включая после `A11y::replay` кэшированного `SliceKind::Conversation`), не обходит lock screen / оверлеи и не ломает `agent_driver`;
  - `aria_label` внешнего `ListItem` и дочерний `Role::Document` не вызывают двойного проговаривания в NVDA / JAWS / VoiceOver.

### Этап 4. Дополнение для NVDA (`appModules/quill.py`)
Цель: полноценный режим обзора NVDA по тексту/подписи обычного сообщения или статье `RichMessage`.

- [ ] Определить стабильный UIA-контракт между Quill и аддоном (идентификация окна Quill, строки `ListItem` и дочернего `ControlType.Document`).
- [ ] Написать `AppModule` + легковесный `BrowseModeTreeInterceptor`:
  - обход UIA-потомков `Document` и построение буфера строк + таблицы диапазонов `(start, end) → (UIAElement, role, heading_level, clickable)`;
  - кастомный `TextInfo` (чтение по строкам, словам, символам, выделение и копирование в буфер обмена);
  - `QuickNavItem` для однобуквенной навигации: `H` / `1`–`6` (заголовки), `K` (ссылки), `L` / `I` (списки), `Q` (цитаты), `T` (таблицы), `B` (кнопки), `X` (чекбоксы), плюс `NVDA+F7` (список элементов сообщения);
  - `Enter` / `Space` → UIA `InvokePattern` (`Action::Click` в Quill);
  - `NVDA+Space` / `Escape` → возврат в обычный режим списка сообщений.
- [ ] Проверить поведение на реальном Windows + NVDA (и при желании — Touch Cursor в JAWS и Scan Mode в Narrator).

### Этап 5. Остальные части панели чата и спецрежимы (после истории)
- [ ] Порядок чтения AccessKit-дерева в Floating-режиме ([`src/ui/app_slice/floating_column.rs`](src/ui/app_slice/floating_column.rs): порядок `Tab` уже починен в `#1800` через `tab_group`/`tab_index`, при необходимости позже выровнять порядок узлов дерева).
- [ ] Плавающие угловые кнопки истории ([`src/ui/jump_buttons.rs`](src/ui/jump_buttons.rs): клавиатурный доступ к контекстному меню «Отметить всё как прочитанное» на `@`, ❤️, опросах).
- [ ] Шапка чата (`conversation-identity` с именем и статусом вместо статичного label), `selection-bar`, `pinned-message-bar`, `player_bar`, `chat_top_bars`, `chat_search_bar`.
- [ ] Композер (`composer-field` с контекстом ответа/редактирования, `composer-note` с `Role::Label`, клавиатурный доступ к меню отправки и записи, единая семантика `ListBox` для всех выпадашек автодополнения) и футеры каналов/ботов.
- [ ] Спецрежимы: треды (`thread-history`), форумы и вкладки тем (`subsection_tabs`), просмотр закреплённых (`pinned_messages/view.rs`), Saved Messages sublists и остальная часть отдельного окна чата (`chat_window/body.rs` вне основной истории — сама история, `KeyboardHome` и `WINDOW_LAYERS` уже закрыты в `#1800`).

---

## 5. Принятые решения

Зафиксировано (Этап 1 реализован в `#1800`, архитектура и правила для Этапов 2–3 утверждены):
- **Строгий `Role::List → Role::ListItem`** + 1-based `aria_position_in_set` / `aria_size_of_set` («X из Y» по загруженному окну) — единообразно для сообщений, **разделителей дат** (`day_separator`, ключ и ID по `civil.day_number()`, `Enter`/`Space`/`Click` → календарь) и плашки **«Непрочитанные сообщения»** (`unread-divider`), все входят в `↑`/`↓` (`#1800`). В multi-select `aria_selected` выставляется на `Role::ListItem`, поэтому `message_a11y` не дублирует статус выделения в `aria_label`.
- **Порядок `Tab` в Floating-режиме** — реализован в `#1800` через stateless `div()` без `.id(...)` в [`floating_column.rs`](src/ui/app_slice/floating_column.rs) и [`shell_layout/view.rs`](src/ui/shell_layout/view.rs) (только в Floating, без влияния на Classic и без изменения z-order).
- **Границы `Role::List` и `history_focus`** — висят на `viewport` внутри `MessageScroller` через `with_viewport(...)`; видимые `jump-to-latest`, `@`, ❤️, 📊 и кнопка `Retry` остаются соседями снаружи `Role::List`.
- **Изоляция `Tab`-стопов и клик мышью** — через `TabStopMap::{begin_skip, end_skip}` + `InteractiveElement::skip_tab_stops(bool)` в завендоренном `third_party/gpui`; строго ЛКМ (`MouseButton::Left`) по строке тихо якорит `chat_ui.focus` без фокус-кольца (ПКМ фокус не меняет), клик по пустому фону оставляет `current == None`; первый кадр входа якорится через `anchor_history_a11y_entry`, а вложенные `PopupMenu`/`Input` не перехватываются навигацией истории.
- **Hover-кнопки `CornerColumn`** ([`src/ui/history/corner_column.rs`](src/ui/history/corner_column.rs), после `#1799`) — всегда `.skip_tab_stops(true)` (не засоряют `Tab` и не зависят от положения мыши), а пункт **«Пересказать пост» / «Показать оригинал»** доступен в контекстном меню сообщения (`order::SUMMARIZE = 52`, [`summary_ui.rs`](src/ui/summary_ui.rs)) строго при `offers_summary(message, session)`.
- **`Escape`** — сохраняет стандартное поведение `CancelSearch` (закрыть верхний слой, иначе закрыть чат), даже с внутренней кнопки сообщения.
- **Визуальное фокус-кольцо (только при клавиатурном вводе, без сдвига layout)** — через [`pressable::focus_ring(cx.theme())`](src/ui/pressable.rs) (`.rounded_md()` на строке/плашке и `.rounded_full()` на дате, скрывается в multi-select): в `#1800` рисуется вокруг сфокусированного `ListItem` и передаётся внутренним контролам при `Tab`, на Этапе 3 добавляется подсветка инлайн-ссылок и спойлеров при `Tab` (работает и без скринридера).
- **Узкая граница `Role::Document` и native-first без громоздкого `MessageDoc` (Этап 2–3)** — для обычных сообщений в `Role::Document` попадает только текст/подпись (без текста `Role::Document` не создаётся), для `RichMessage` — всё тело статьи целиком (без вложенного второго `Role::Document`); вешается через явную opt-in обёртку `message_document_root(("msg-doc", msg_id), ...)` только в точках монтирования истории (не на `text_at`/`rich_text_reserving` и не на всю строку), поэтому реакции, комментарии, кнопки бота, медиа-контролы и `link-preview` остаются снаружи как обычные `Tab`-контролы. Вместо отдельного большого `MessageDoc` развиваем [`src/message_a11y.rs`](src/message_a11y.rs) (дробим только при приближении к лимиту 1000 строк) + один маленький общий разборщик текста поверх [`styled_runs`](src/text/mod.rs), локальные роли на реальных GPUI-блоках и плоские синтетические дети точечно внутри [`SelectableRichText`](src/ui/selectable_text.rs) (только на `row_focused && a11y_tree_wanted(window)`).
- **Разметка в `aria_label` при `↑`/`↓` (Этап 2)** — объявляем структурные блоки (включая уровень заголовков `1..6`, цитаты, блок кода + язык, нераскрытые спойлеры, списки, таблицы) и ссылки в тексте; инлайн-код не объявляем; итог по интерактивам в конце не добавляем.
- **Альбомы и одиночные вложения (Этап 2)** — одиночные файлы/аудио/фото/видео читаются целиком на `ListItem`; у альбомов (2+ элементов) на `ListItem` звучит короткая сводка (+ общая подпись, если она одна, или у `PaidMedia`; без списка имён файлов и без «с подписями»), а при переходе внутрь по элементам (`Tab` / `Shift+Tab`) каждый элемент читает `Тип N из M, [метаданные], [личная подпись в конце]` (у файлов/аудио — на основной кнопке `doc-disc`/`audio-play`, без дублирующего tab-стопа `doc-chip-name`; у `PaidMedia` общую подпись на плитках не дублируем).
- **Опросы и чек-листы (Этап 2)** — на `ListItem` при `↑`/`↓` озвучиваются вместе с вариантами ответа / пунктами задач и их статусами; в [`message_poll.rs`](src/ui/message_poll.rs) интерактивность ветвится строго по `poll_answer_for_tap(poll, index).is_some()`, а в [`message_checklist.rs`](src/ui/message_checklist.rs) пункты при `!can_mark_tasks_as_done` получают `Role::Label` со статусом (без правок GPUI на Этапе 2).

---

## 6. Возможные улучшения позже

- **Навигация по плиткам альбома стрелками `←` / `→` (`HistoryRow::Album`)**: опциональный шорткат для шага только по плиткам альбома (фото/видео/файлы в [`album_tile.rs`](src/ui/history/album_tile.rs) и [`file_album.rs`](src/ui/history/file_album.rs)) с остановкой на границах альбома, без влияния на не-альбомные сообщения, `multi-select` и открытые `PopupMenu`/`Input`. Пока вынесено за рамки основного плана, так как все элементы альбома уже доступны по `Tab` / `Shift+Tab` внутри сфокусированного сообщения.
