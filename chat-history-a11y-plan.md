# Доступность панели чата и истории сообщений: идея и план реализации

Черновик архитектуры и пошагового плана реализации доступности истории сообщений в Quill (включая «веб-подобную» семантическую разметку сообщений и интеграцию с режимом обзора NVDA без WebView).

---

## 1. Ключевая идея

Сделать историю сообщений максимально удобной для незрячих пользователей на всех платформах и скринридерах, объединив **два уровня взаимодействия**:

1. **Обычный режим (список сообщений, `↑/↓` + `Tab`) — работает везде без плагинов**:
   - История сообщений — полноценный **`Role::List`** со строками **`Role::ListItem`** и одним основным таб-стопом (`history_focus`).
   - При навигации `↑/↓` каждый `ListItem` озвучивается целиком через `aria_label` (включая понятное, аккуратное проговаривание разметки: заголовков, цитат, кода, спойлеров, списков, чек-листов, опросов, альбомов, наличия ссылок и кнопок).
   - **Изолированная навигация внутри текущего сообщения (`Tab` + `←`/`→` в альбомах)**:
     - снаружи истории и на всех несфокусированных строках внутренние таб-стопы подавлены (`.skip_tab_stops(true)` в завендоренном GPUI), поэтому вход в историю с любой стороны (`Tab` из шапки или `Shift+Tab` со стороны композера / плавающих кнопок перехода) всегда попадает прямо на `history_focus` (само сообщение), а `Tab` никогда не перескакивает в соседние видимые сообщения;
     - `Tab` / `Shift+Tab` внутри истории проходят **только по интерактивным элементам текущего сфокусированного сообщения** (существующие контролы — фото/плитки альбома, файлы, аудио, реакции, кнопки бота, `link-preview`, копирование кода, fact-check — уже работают с Этапа 1 / `#1800`, плюс инлайн-ссылки и спойлеры внутри текста на Этапе 3; hover-кнопки `CornerColumn` в `Tab` не мешают), а на границе выходят наружу к видимым кнопкам перехода (`jump-to-latest`, `@`, ❤️, 📊) и композеру или назад к шапке — привычно как в Unigram;
     - **`←` / `→` на альбоме (`HistoryRow::Album`)** (Этап 3) листают **только плитки альбома** (фото/видео/файлы), останавливаясь на границах альбома (не выкидывая в композер); на обычных не-альбомных сообщениях `←`/`→` ничего не делают;
     - **`↑` / `↓`** в любой момент (даже если фокус стоит на кнопке/фото/ссылке внутри сообщения, кроме открытых `PopupMenu`/`Input`) возвращают фокус на `history_focus` и переходят на соседний элемент списка;
     - **`Enter` / `Space` / `Shift+F10`** действуют на текущий элемент (само сообщение, разделитель даты или конкретное фото альбома / ссылку / кнопку / реакцию); `Escape` сохраняет обычное поведение `CancelSearch` (закрыть верхний слой, иначе закрыть чат).
2. **Структурированное «веб-подобное» поддерево сообщения (`Role::Document`) — для режима обзора**:
   - Внутри текущего сфокусированного `ListItem` (лениво, только когда `self.a11y_tree_wanted(window)`) строится семантическое AccessKit-поддерево (`Role::Document`): заголовки с уровнем (`Heading` + `aria_level`), абзацы (`Paragraph`/`Label`), кликабельные ссылки (`Link` + `Action::Click`), списки (`List`/`ListItem`), цитаты (`Blockquote`), блоки кода (`Code`), таблицы (`Table`/`Row`/`Cell`), кнопки и чекбоксы (`Button`, `CheckBox`).
   - Для **NVDA (Windows)** пишется небольшое дополнение (`appModules/quill.py`) с `BrowseModeTreeInterceptor`, которое позволяет перевести фокус в **режим обзора только по тексту и структуре выбранного сообщения** — как в браузере (`↑/↓` по строкам, `Ctrl+←/→` по словам, `H`/`1`–`6`, `K`, `L`/`I`, `Q`, `T`, `B`, `NVDA+F7`, `Enter` по ссылкам и кнопкам), без использования WebView/Electron.
   - Та же самая структура одновременно улучшает работу без плагинов в **JAWS** (Touch Cursor + опционально скрипт с Virtual Viewer), **Windows Narrator** (Scan Mode), **macOS VoiceOver** (`VO+Shift+Down`) и **Linux Orca**.

### Единый источник правды (`MessageDoc`)
Чтобы не поддерживать две расходящиеся реализации (отдельно плоский текст в `message_a11y.rs` и отдельно AccessKit-узлы в UI), вводится общая промежуточная модель `MessageDoc` (семантическое дерево сообщения):
- из `MessageDoc` генерируется **`aria_label`** на `ListItem` (для быстрого чтения `↑/↓` на всех скринридерах без молчания и без «группа, N элементов»);
- из того же `MessageDoc` строится **дочернее AccessKit-поддерево `Role::Document`** (для режима обзора и нативных курсоров).

### Производительность (нулевой оверхед без скринридера)
- Построение `MessageDoc` и AccessKit-поддерева `Role::Document` гейтится по единому `self.a11y_tree_wanted(window)` (активная доступность окна `window.is_a11y_active()` или форсинг `set_a11y_forced(true)` в тестах). Когда скринридер / AT не запущены, GPUI не строит AccessKit-дерево и не вызывает `a11y_synthetic_children` — `MessageDoc` вообще не создаётся.
- Даже при `a11y_tree_wanted(window) == true` подробное поддерево `Role::Document` строится **только для сфокусированного сообщения** (или с кэшированием по `MessageId`), а не для всех 20–30 видимых строк сразу.
- При этом **клавиатурная навигация** по контролам сообщения, инлайн-ссылкам/спойлерам (`Tab`) и плиткам альбома (`←`/`→`) работает **и с выключенным скринридером**: список инлайн-ссылок/спойлеров вычисляется на лету только для одного текущего сфокусированного сообщения и только пока фокус в истории (нулевой оверхед при работе мышью и скролле).

---

## 2. Иерархия AccessKit-дерева

```text
Role::List ("История сообщений, <название чата>")      ← history_focus (tab_stop: true)
 ├── Role::ListItem ("Сегодня", posinset/setsize)       ← разделитель даты (Action::Click → календарь)
 ├── Role::ListItem ("Непрочитанные сообщения", posinset/setsize) ← unread-divider
 ├── Role::ListItem (id, aria_label, posinset/setsize)  ← обычная видимая строка (skip_tab_stops: true)
 └── Role::ListItem (id, aria_label, active_descendant) ← сфокусированная строка (внутр. таб-стопы активны при фокусе в истории)
      └── Role::Document                                ← маркер для NVDA-плагина и режима обзора
           ├── Role::Heading (aria_level = 1..6)
           ├── Role::Paragraph / Role::Label + Role::Link (Action::Click)
           ├── Role::List → Role::ListItem              ← список внутри текста сообщения
           ├── Role::Blockquote / Role::Code
           ├── Role::Table → Role::Row → Role::Cell
           └── Role::Button / Role::CheckBox            ← спойлеры, кнопки бота, опрос, чек-лист, реакции
```

Почему именно `Role::List` + `Role::ListItem` → `Role::Document`:
- `Role::ListItem` (в отличие от `ListBoxOption`, который в `accesskit_macos` мапится в `AXStaticText` и по ARIA не допускает интерактивных детей) корректно содержит вложенную структуру на Windows (`UIA_ListItemControlTypeId`), macOS (`AXGroup`) и Linux (`AtspiRole::ListItem`).
- В обычном режиме нет лишнего «не выделено» на каждом сообщении; состояние выделения (`aria_selected`) выставляется только в режиме multi-select.
- Вложенный `Role::Document` чётко отделяет внешний список сообщений от списков внутри текста сообщения и служит однозначной точкой входа для NVDA-плагина.

---

## 3. Подтверждённые ограничения стека (учитывать в реализации)

Проверено по исходникам завендоренного `third_party/gpui` и крейтов AccessKit в `Cargo.lock`:

1. **`third_party/gpui`**:
   - В [`third_party/gpui/src/elements/div.rs`](third_party/gpui/src/elements/div.rs) уже есть `.role(...)`, `.aria_level(...)`, `.aria_position_in_set(...)`, `.aria_size_of_set(...)`, `.aria_row_index/column_index/row_count/column_count(...)`, `.aria_expanded(...)`, `.aria_toggled(...)`, `.on_a11y_action(...)`.
   - [`A11ySubtreeBuilder`](third_party/gpui/src/window/a11y.rs) сейчас умеет пушить только плоские листья (`push_child` → `push_leaf`) без регистрации `on_a11y_action`. Для инлайн-ссылок/кода/спойлеров внутри параграфа потребуется небольшая доработка `A11ySubtreeBuilder` (поддержка вложенных групп и привязки `Action::Click` к синтетическому `NodeId`), плюс при желании `url` на узле `Role::Link` (для AT-SPI `Hyperlink`).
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
  - Рендер-часть вынесена в новый файл [`src/ui/history_a11y_render.rs`](src/ui/history_a11y_render.rs) (~590 строк), а [`src/ui/history_a11y.rs`](src/ui/history_a11y.rs) уже ~1238 строк с тестами (вплотную к лимиту CI) — новую логику Этапов 2–3 выносить в отдельные модули.
  - **Шов Этапа 2**: `history_row_a11y_name(row)` в [`src/ui/history_a11y_render.rs`](src/ui/history_a11y_render.rs) (вызывается только при `self.a11y_tree_wanted(window)`).
  - **Шов Этапа 3**: `wrap_history_row_a11y(...)` в [`src/ui/history_a11y_render.rs`](src/ui/history_a11y_render.rs).
  - **Первый кадр фокуса (`anchor_history_a11y_entry`)**: `begin_history_a11y_frame` подхватывает стартовый элемент в первом же кадре фокуса (чтобы быстрый второй `Tab` попадал на контролы строки до отложенного `history_a11y_focus_sync`), не трогая уже валидный курсор и не сбивая `selection_anchor` (в неактивном окне `HistoryFocus` остаётся `Away`).
  - **Гард `PopupMenu` / `Input`**: `history_a11y_key` возвращает `Some(false)` при `Self::focus_is_within(window, &["PopupMenu", "Input"])`, а `history_overlay_blocked` учитывает открытый `PopupMenu` — все новые обработчики Этапа 3 обязаны соблюдать этот гард.
  - **Тесты**: `window.focus_next(cx)` не переводит input modality в `Keyboard` (в отличие от реального `simulate_keystrokes("tab")`).

### Этап 2. Единая семантическая модель сообщения (`MessageDoc`) и обновление `message_a11y.rs`
Цель: полноценное, локализованное озвучивание всех типов сообщений и их разметки при `↑/↓` из единой модели.

- [ ] Спроектировать чистую структуру `MessageDoc` (в библиотечном крейте `src/`, без UI-зависимостей, легко покрываемую unit-тестами):
  - метаданные (прочитано/не прочитано, отправитель, `via @bot`, ответ с цитатой, переслано от, закреплено; **без** «статуса выделения» в тексте — `aria_selected` уже выставляется на `Role::ListItem` в `wrap_history_row_a11y`, чтобы не было двойного озвучивания в multi-select);
  - семантические блоки тела: `Heading { level, runs }`, `Paragraph { runs }`, `Blockquote { collapsible, expanded, runs }`, `CodeBlock { language, text }`, `List { ordered, items }`, `Table { rows }`, `Media { ... }`, `Album { kind, items, shared_caption }`, `Poll { ... }`, `Checklist { ... }`, `LinkPreview { ... }`, `FactCheck { ... }`, `InlineKeyboard { ... }`, `Comments { count }`, `Reactions { ... }`;
  - инлайн-элементы (`InlineRun`): обычный текст, `Link { label, target }`, `Code`, `Spoiler { revealed, text }`, `Mention`, `Hashtag`, `BotCommand`, `Timestamp`.
- [ ] Закрыть текущие пробелы в [`src/message_a11y.rs`](src/message_a11y.rs):
  - **`MessageContent::RichMessage` и `FormattedText` (`entities`)**:
    - в `aria_label` при `↑/↓` **объявлять структурные блоки** (включая **уровень заголовков** `1..6`, цитаты, блоки кода с языком, нераскрытые спойлеры без зачитывания скрытого текста, списки, таблицы) и **ссылки** в тексте;
    - **не** объявлять **инлайн-код** и **не** добавлять итог по интерактивам в конце (вроде «2 ссылки, 3 кнопки»).
  - **Одиночные вложения и альбомы (`HistoryRow::Album` и `PaidMedia`)**:
    - **одиночное сообщение** (1 файл, 1 аудио, 1 фото, 1 видео, 1 голосовое) — сразу озвучивается целиком на `ListItem`;
    - **альбом (2+ элементов)** на `ListItem` при `↑/↓` — компактная сводка (как идея в Unigram): при наличии ровно 1 общей подписи (или у `PaidMedia` с подписью) — `3 фото, <общая подпись>` / `3 файла, <общая подпись>` / `4 аудиофайла, <общая подпись>` (выбор общей подписи синхронизировать с визуальным пузырём в [`src/ui/history/mod.rs`](src/ui/history/mod.rs)); без общей подписи (0 подписей или 2+ индивидуальных) — только сводка (`3 фото, 1 видео` / `3 файла` / `4 аудиофайла`, без пометки «с подписями»);
    - **элементы внутри альбома** (`Tab`): на плитках в [`src/ui/history/album_tile.rs`](src/ui/history/album_tile.rs) и на **основной** кнопке каждого файла/аудио в [`src/ui/history/file_album.rs`](src/ui/history/file_album.rs) озвучивать `Тип N из M, [длительность/спойлер/имя/размер], [личная подпись элемента в конце]` (через спойлеро-безопасный форматтер `MessageDoc`; у `PaidMedia` общую подпись на плитках не дублировать; на второстепенных кнопках файла вроде «Показать в папке» подпись не дублировать).
  - **Опросы и чек-листы**:
    - на `ListItem` при `↑/↓` озвучивать **вместе с вариантами/пунктами**: у опроса — тип (анонимный/публичный/викторина/закрытый), вопрос, варианты (с процентами, отметкой выбранного и правильного ответа / пояснением викторины, если открыто) и число голосов; у чек-листа — заголовок, счётчик выполненных и пункты со статусом (выполнено / не выполнено);
    - починить контролы внутри сообщений: в [`src/ui/message_poll.rs`](src/ui/message_poll.rs) заменить `"Vote for option 1"` на текст варианта + процент/выбор (и `aria_toggled` / `Role::CheckBox` для multi-answer), а в [`src/ui/message_checklist.rs`](src/ui/message_checklist.rs) перевести пункты на `Role::CheckBox` + `aria_toggled(done)` с текстом пункта.
  - **Прочее**: кнопки бота (`reply_markup`), число комментариев канала, платные медиа, локализованный формат времени с учётом `ClockStyle` из [`src/local_time.rs`](src/local_time.rs) (как в `chat_row_a11y.rs`).
- [ ] Реализовать рендер `MessageDoc → aria_label` с локализованными строками в `lang/en/...` и unit-тестами, подключив его в шов `history_row_a11y_name(row)` в [`src/ui/history_a11y_render.rs`](src/ui/history_a11y_render.rs).

### Этап 3. Дочернее AccessKit-поддерево (`Role::Document`), инлайн-ссылки/спойлеры (`Tab`) и навигация по альбомам (`←`/`→`)
Цель: сфокусированное сообщение экспортирует живую веб-подобную структуру в AccessKit с рабочими кликами (при `self.a11y_tree_wanted(window)`), а клавиатурная навигация по инлайн-ссылкам/спойлерам (`Tab`) и плиткам альбома (`←`/`→`) работает **как со скринридером, так и без него**. Новую логику выносить в отдельные модули (не раздувать [`src/ui/history_a11y.rs`](src/ui/history_a11y.rs), который уже у лимита строк).

- [ ] Доработать `A11ySubtreeBuilder` в [`third_party/gpui/src/window/a11y.rs`](third_party/gpui/src/window/a11y.rs):
  - поддержка вложенных синтетических контейнеров (`push_group` / `pop` или замыкание `with_child_group`),
  - регистрация `Action::Click` для синтетических узлов (чтобы клик по синтетической `Role::Link` вызывал `InlineAction`),
  - при необходимости — проброс `url` в `accesskit::Node` для ссылок.
- [ ] Эмитить поддерево `Role::Document` из `MessageDoc` через шов `wrap_history_row_a11y` в [`src/ui/history_a11y_render.rs`](src/ui/history_a11y_render.rs) только для сфокусированного сообщения (`row_focused`) при `self.a11y_tree_wanted(window)`:
  - для `RichBlock` — повесить семантические роли (`Heading` + `aria_level`, `List`/`ListItem`, `Table`/`Row`/`Cell`, `Details`/`Button`) прямо на соответствующие блоки в [`src/ui/message_text/rich_block_element.rs`](src/ui/message_text/rich_block_element.rs) или собрать их централизованно из `MessageDoc`;
  - для инлайн-сущностей (`Link`, `Code`, `Spoiler`, `Blockquote`, `PreCode`) — генерировать синтетические узлы со стабильными `NodeId` и `Action::Click` → существующие обработчики `InlineAction` / раскрытия спойлера / копирования кода;
  - для альбомов (`AlbumKind::Media` / `Files` / `Music`) — каждый элемент и его полная форматированная подпись (со ссылками/спойлерами) идут последовательными блоками; в [`src/ui/history/album_tile.rs`](src/ui/history/album_tile.rs) обеспечить `.role(Role::Button)` и локализованный label (`Тип N из M, ... [подпись в конце]`) также для плиток под спойлером (`covered == true`).
- [ ] Расширить клавиатурную навигацию внутри текущего сообщения (**работает и с выключенным скринридером**, вычисляется только для одного сфокусированного сообщения, с опорой на `row_focused` из `begin_history_a11y_frame` / `anchor_history_a11y_entry`, чтобы работала с первого же кадра входа в историю):
  - **инлайн-ссылки, спойлеры и копируемый код в тексте**: включить в порядок `Tab` / `Shift+Tab` текущего сообщения (наравне с существующими контролами сообщения, уже работающими с `#1800`), с визуальной подсветкой/рамкой вокруг активного текстового диапазона и активацией по `Enter` / `Space`;
  - **`←` / `→` на альбомах (`HistoryRow::Album`)**: шаг **только по плиткам альбома** (фото/видео/файлы) с переносом фокуса и визуального фокус-кольца на выбранную плитку и остановкой на границах альбома; на не-альбомных сообщениях ничего не делают; в режиме multi-select не мешать переключению выделения по `Space`;
  - **обязательные гарды из `#1800`**: не перехватывать клавиши, когда `Self::focus_is_within(window, &["PopupMenu", "Input"])` или `self.history_overlay_blocked(window, cx)`;
  - **`↑` / `↓`**: в любой момент (кроме `PopupMenu`/`Input`) возвращают фокус на `history_focus` и переходят на соседнее сообщение;
  - **`Enter` / `Space` / `Shift+F10`**: активация / контекстное меню текущего активного элемента (самого сообщения, конкретной плитки альбома, инлайн-ссылки, спойлера или кнопки).
- [ ] Проверить в headless AccessKit-тестах (для проверки клавиатурной модальности использовать реальный `simulate_keystrokes("tab")`, а не `window.focus_next(cx)`), что:
  - дерево не раздувается на несфокусированных сообщениях;
  - при `a11y_tree_wanted(window) == false` поддерево `Role::Document` не строится, но клавиатурная навигация по инлайн-ссылкам/спойлерам (`Tab`) и плиткам альбома (`←`/`→`) продолжает работать (в том числе с первого кадра после входа в историю);
  - `Tab`/`Shift+Tab` проходят все интерактивные элементы текущего сообщения (включая инлайн-ссылки) и выходят наружу, `←`/`→` листают только плитки альбома и не ломают открытые `PopupMenu`/`Input` внутри строки;
  - `Action::Click` по ссылке/спойлеру/кнопке внутри `Role::Document` реально срабатывает;
  - `aria_label` внешнего `ListItem` не вызывает двойного проговаривания в NVDA / JAWS / VoiceOver.

### Этап 4. Дополнение для NVDA (`appModules/quill.py`)
Цель: полноценный режим обзора NVDA по тексту и структуре выбранного сообщения.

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

Зафиксировано (Этап 1 реализован в `#1800`, правила для Этапов 2–3 утверждены):
- **Строгий `Role::List → Role::ListItem`** + 1-based `aria_position_in_set` / `aria_size_of_set` («X из Y» по загруженному окну) — единообразно для сообщений, **разделителей дат** (`day_separator`, ключ и ID по `civil.day_number()`, `Enter`/`Space`/`Click` → календарь) и плашки **«Непрочитанные сообщения»** (`unread-divider`), все входят в `↑`/`↓` (`#1800`). В multi-select `aria_selected` выставляется на `Role::ListItem`, поэтому `MessageDoc` на Этапе 2 не дублирует статус выделения в `aria_label`.
- **Порядок `Tab` в Floating-режиме** — реализован в `#1800` через stateless `div()` без `.id(...)` в [`floating_column.rs`](src/ui/app_slice/floating_column.rs) и [`shell_layout/view.rs`](src/ui/shell_layout/view.rs) (только в Floating, без влияния на Classic и без изменения z-order).
- **Границы `Role::List` и `history_focus`** — висят на `viewport` внутри `MessageScroller` через `with_viewport(...)`; видимые `jump-to-latest`, `@`, ❤️, 📊 и кнопка `Retry` остаются соседями снаружи `Role::List`.
- **Изоляция `Tab`-стопов и клик мышью** — через `TabStopMap::{begin_skip, end_skip}` + `InteractiveElement::skip_tab_stops(bool)` в завендоренном `third_party/gpui`; строго ЛКМ (`MouseButton::Left`) по строке тихо якорит `chat_ui.focus` без фокус-кольца (ПКМ фокус не меняет), клик по пустому фону оставляет `current == None`; первый кадр входа якорится через `anchor_history_a11y_entry`, а вложенные `PopupMenu`/`Input` не перехватываются навигацией истории.
- **Hover-кнопки `CornerColumn`** ([`src/ui/history/corner_column.rs`](src/ui/history/corner_column.rs), после `#1799`) — всегда `.skip_tab_stops(true)` (не засоряют `Tab` и не зависят от положения мыши), а пункт **«Пересказать пост» / «Показать оригинал»** доступен в контекстном меню сообщения (`order::SUMMARIZE = 52`, [`summary_ui.rs`](src/ui/summary_ui.rs)) строго при `offers_summary(message, session)`.
- **`Escape`** — сохраняет стандартное поведение `CancelSearch` (закрыть верхний слой, иначе закрыть чат), даже с внутренней кнопки сообщения.
- **Визуальное фокус-кольцо (только при клавиатурном вводе, без сдвига layout)** — через [`pressable::focus_ring(cx.theme())`](src/ui/pressable.rs) (`.rounded_md()` на строке/плашке и `.rounded_full()` на дате, скрывается в multi-select): в `#1800` рисуется вокруг сфокусированного `ListItem` и передаётся внутренним контролам при `Tab`, на Этапе 3 добавляется подсветка инлайн-ссылок/спойлеров и перенос на плитки альбома при `←`/`→` (работает и без скринридера; генерация `Role::Document` гейтится строго по `self.a11y_tree_wanted(window)`).
- **Разметка в `aria_label` при `↑`/`↓` (Этап 2)** — объявляем структурные блоки (включая уровень заголовков `1..6`, цитаты, блок кода + язык, нераскрытые спойлеры, списки, таблицы) и ссылки в тексте; инлайн-код не объявляем; итог по интерактивам в конце не добавляем.
- **Альбомы и одиночные вложения (Этап 2–3)** — одиночные файлы/аудио/фото/видео читаются целиком на `ListItem`; у альбомов (2+ элементов) на `ListItem` звучит короткая сводка (+ общая подпись, если она одна, или у `PaidMedia`; без «с подписями»), а при переходе внутрь по элементам (`Tab` / `←`/`→`) каждый элемент читает `Тип N из M, [метаданные], [личная подпись в конце]` (у файлов/аудио — на основной кнопке; у `PaidMedia` общую подпись на плитках не дублируем).
- **Опросы и чек-листы (Этап 2–3)** — на `ListItem` при `↑`/`↓` озвучиваются вместе с вариантами ответа / пунктами задач и их статусами; параллельно чинятся подписи/роли контролов внутри [`message_poll.rs`](src/ui/message_poll.rs) и [`message_checklist.rs`](src/ui/message_checklist.rs).
