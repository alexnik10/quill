# Требования: доступность для скринридеров и клавиатурная навигация списка чатов Quill

> **Статус:** согласованная спецификация Фазы 1 (прошла техническое ревью по коду `quill`, `gpui-pre`/`gpui-base`/`gpui-component`, адаптерам AccessKit 0.25 и CI-проверкам репозитория).
> **Область:** список чатов и непосредственно прилегающие элементы сайдбара (шапка сайдбара, папки, поиск, истории, архив, сообщества, форумы, мультивыбор, контекстные меню, переходы фокуса между списком и областью чата).
> **Референс:** `TelegramMessenger/Unigram` (ветка `develop`, коммит `7b8fe094`), адаптированный под архитектуру Quill и ограничения AccessKit.

---

## 1. Общие принципы

1. **Единое чтение строки чата по модели Unigram.** Строка чата озвучивается одной связной плоской строкой `aria_label` в порядке `ChatCell.UpdateAutomation` из Unigram (секретный чат → тип и название → статусы → закреплён → непрочитанные / упоминания / реакции → без звука → превью → дата/статус), дополненной значимыми визуальными сигналами Quill (черновик, активность «печатает…», статус отправки, «отмечен как непрочитанный», непрочитанные темы форума, активный видеочат, промо). Кольцо историй и теги папок не включаются (как в Unigram).
2. **Один таб-стоп на группу.** Список чатов, вкладки разделов, вкладки папок, лента историй и результаты поиска не должны плодить десятки таб-стопов: вход/выход по `Tab`/`Shift+Tab`, перемещение внутри — стрелками.
3. **Чёткое разделение на Фазу 1 и Фазу 2.** Всё, что относится непосредственно к списку чатов и сайдбару (включая два минимальных патча: ~20 строк в `third_party/gpui-pre` для combobox `aria_active_descendant_for` в поиске и ~10 строк в `third_party/gpui-base` для скролла сфокусированной вкладки), входит в **Фазу 1**. Расширения `aria_live` в `gpui-pre`, `focus_opened_chat` для read-only чатов/форумов, глобальные landmarks окна и смежные поверхности (`Contacts`/`Calls`, `chat_preview_overlay`) вынесены в **Фазу 2**.
4. **Совместимость с `agent::ui_driver` и тестами.** Все существующие `a11y_tag` (`PART_ROWS`, `PART_FOLDERS`, `PART_SEARCH`, `PART_RESULTS`, `CONTROLS`, `ARCHIVE`, `chat=<id>`) остаются на элементах с `.role(...)`, а `.id(...)` / `.test_support()` на внутренних бейджах не удаляются, чтобы не ломать UI-драйвер и тесты.
5. **Локализация.** Все доступные имена, описания и счётчики (включая захардкоженное `"{count} selected"` в `select_bar.rs`) идут через `quill::lang` с корректными формами множественного числа.
6. **Без изменений визуала и поведения мыши.** Внешний вид приложения (вёрстка, отступы, стили, анимации, hover/active-состояния, тултипы, Glass Bar) и взаимодействие мышью (клики, скролл, peek-сайдбар, отсутствие лишней клавиатурной подсветки от кликов мышью) не должны измениться. **При этом поведение клавиатурного фокуса и его визуальная индикация (`focus_ring_visible`, клавиатурная подсветка активной строки `nav_fill`) могут изменяться** в рамках требований этой спецификации.

---

## 2. Архитектура фокуса и дерева доступности (Фаза 1)

### 2.1. Разделение внешнего сайдбара и `#chat-rows` (исправление Glass Bar, `folder_rail`, порядка `Tab` и `aria_active_descendant`)
Сейчас `#sidebar` отслеживает `focus_sidebar` (`tab_stop: false`) и не имеет `.role(...)`, а при включённом Glass Bar (`header_glass.rs:34-105`) или `folder_rail` (`sidebar.rs:50-59`) `#sidebar` оборачивает только шапку `bar`, тогда как `body` (`#chat-rows` / `#search-results`) и `#folder-rail` лежат **соседями**. Вешать `tab_stop(true)` на внешний контейнер сайдбара тоже нельзя: в `gpui-pre` контейнер попадает в `TabStopMap` **раньше** своих детей.

**Требование:**
- Повесить `.track_focus(&self.focus_sidebar)` (`tab_stop(false)`) и **общие обработчики `.on_action(...)` (`chat_list_key_handlers` без `key_context`)** на **единый корневой элемент, возвращаемый `QuillApp::sidebar()`** (`sidebar-with-folder-rail` / `#sidebar-glass` / `#sidebar` / `sidebar_auth`, но **не** на `sidebar_slot` в `app_slice.rs`, т.к. он не используется в `Connecting`/`Synthetic`):
  - `focus_sidebar.contains_focused(window, cx)` стабильно возвращает `true` во всех режимах (включая Glass Bar и `folder_rail`) для `escape_to_chat_list`, `release_sidebar_focus` и `sidebar_peek_held`.
  - Обработчики `.on_action(ChatListUp/Down/PageUp/PageDown/Left/Right)` остаются на dispatch-пути как для `#chat-rows`, так и для `#sidebar-search` (когда `#chat-rows` не смонтирован).
- Непосредственно на контейнер списка строк `#chat-rows` повесить отдельный `FocusHandle`: **`focus_chat_list`** с **`tab_stop(true)`**, **`.role(Role::ListBox)`** и **`.key_context(CHAT_LIST_CONTEXT)`** (чтобы `Up/Down/Home/End/Enter` списка не срабатывали в шапке, папках и `select-bar`):
  - Список чатов автоматически оказывается на правильном месте в порядке `Tab` (после поиска и панели мультивыбора).
  - На вкладках «Контакты» и «Звонки» `#chat-rows` не рендерится, поэтому в сайдбаре не остаётся «мёртвого» фокусируемого контейнера.
  - Хранить новые `FocusHandle` (`focus_chat_list`, `focus_story_tray`) внутри `OnScreen` (`ChatListUi`, `StoryStripState`), а не на `QuillApp` (требование `scripts/check-screen-state.py`).
  - В `on_focus_in` / `on_focus_out` для `focus_chat_list` явно вызывать `notify_sidebar(cx)`, чтобы кешированный слайс `AppSlice::Sidebar` всегда перерисовывал/снимал рамку фокуса (без этого `a11y_focus_moved()` инвалидирует кеш только при активном a11y).
  - `chat_list_key_scope` проверяет `self.focus_chat_list.is_focused(window)` для обычного списка.
- Обновить все точки перевода фокуса в список чатов (и тесты `chat_list_keys_tests.rs`, `glass/scene_tests.rs:169`, `context_menu_focus_tests.rs:121`):
  - `keyboard_home` (`src/ui/app_render/mod.rs:158-167`): поставить `focus_chat_list` **перед** `focus_sidebar` (`reaches_actions` сам пропустит его на `Contacts`/`Calls`/`Auth`).
  - `back_to_chat_list` (`chat_list_keys.rs:614`), `close_search_ui` (`search_ui/mod.rs:387`), `FocusSidebar` (`app_render/mod.rs:284`).

### 2.2. `aria_active_descendant()`, виртуализация и AccessKit Actions
- **Список чатов (`#chat-rows`):**
  - **Как в Unigram — без `aria_label` на контейнере** (во всех видах: «Все», папка, «Непрочитанные», «Архив», «Сообщество», мультивыбор), чтобы скринридер не зашумлял навигацию лишними названиями контейнеров при каждом входе в список.
  - На `#chat-rows` задаются только роль (`.role(Role::ListBox)` в обычном режиме, `.role(Role::List)` в мультивыборе — см. п. 2.3), `.aria_size_of_set(total_selectable_rows)` и `.a11y_tag(PART_ROWS)`.
  - **Пустой список (`total_selectable_rows == 0`):** когда в текущем виде нет выбираемых строк (пустая папка, «Непрочитанные», пустой «Архив», загрузка скелетонов), отключать `tab_stop` у `#chat-rows` (или не монтировать его), чтобы `Tab` не упирался в пустой мёртвый список.
  - Каждая отрендеренная выбираемая строка (`Archive`, `Chat`, `Community`) имеет стабильный `.id(...)`, **1-based `.aria_position_in_set(...)` среди выбираемых строк** (не сырой индекс из `chat_list.items`, т.к. `ChatListItem::StoryStrip` лежит в `items[0]` и не является строкой списка) и, когда является текущей клавиатурной строкой (`chat_list.keys.list`), вызывает **`.aria_active_descendant()`**.
  - **Уникальность `ListRow` в кадре:** `gpui-pre/src/window/a11y.rs:914` паникует в debug при двух `.aria_active_descendant()` за один кадр — гарантировать уникальность `ListRow` среди рендерящихся элементов (включая `ChatListFilter::Unread`, где объединяются `chats` и `archived`).
  - **Вход фокуса на `#chat-rows` (как в Unigram):** когда фокус попадает на `focus_chat_list` с клавиатуры или при активном скринридере (`window.last_input_was_keyboard() || self.screen_reader_on(window)` — по `Tab` / `Shift+Tab` / `FocusSidebar` / `Escape`, но **не** по `a11y_tree_wanted`, чтобы на macOS с Raycast/Rectangle/1Password не вспыхивал `nav_fill` от кликов мышью), всегда должна быть выделена конкретная строка (без состояния «фокус на пустом контейнере»): если в `chat_list.keys.list` уже есть строка из текущего списка — остаётся она; иначе выбирается **строка открытого чата** (если он есть в текущем списке), иначе **строка 0** (с подскроллом в видимую область и `.aria_active_descendant()`). Открытый чат при этом не меняется (`SingleSelectionFollowsFocus=false`). *(Выполнять в `on_focus_in` через `defer_screen_in` + `in_window_scope(None, ...)` + `notify_sidebar(cx)` по требованию `scripts/check-window-scope.py`; при закрытии поиска кликом мыши по `✕` не зажигать лишнюю клавиатурную подсветку; обновить соответствующие старые проверки `highlighted == None` в `chat_list_keys_tests.rs`.)*
  - **Скролл за пределы `v_virtual_list`:** если пользователь прокрутил список колесом мыши так, что выделенная строка вышла из видимого диапазона `range`, следующее нажатие навигационной клавиши опирается на сохранённый `ListRow` / индекс и сразу подскролливает новую строку в видимую область (`ScrollStrategy::Nearest`; `v_virtual_list` применяет `deferred_scroll_to_item` до вычисления видимого диапазона в том же кадре).
  - **Исчезновение выделенной строки:** если выделенный чат был архивирован, удалён, прочитан в фильтре «Непрочитанные» или убран из папки, запоминать последний известный индекс и переводить выделение на ближайшего соседа `min(old_ix, new_len - 1)`, а не сбрасывать на индекс 0.
  - **Возврат из Архива / Сообщества по `Escape`:** восстанавливать `chat_list.keys.list` на `ListRow::Archive` или `ListRow::Community(id)` и подскролливать к нему.
- **AccessKit Actions на строках списка (`.on_a11y_action`):**
  - `Action::Click` — **подключить явно** на тот же обработчик открытия/переключения чекбокса, что и `Enter` (без завязки на координаты: встроенный fallback `gpui-pre` кликает в `bounds.center()`, что на строках форума может попадать в чипы `forum-jump`, а на частично обрезанных строках в `v_virtual_list` — мимо clip-области).
  - `Action::Focus` — перевести фокус на `focus_chat_list`, выбрать эту строку в `chat_list.keys.list` и подскроллить её в видимую область.
  - `Action::ScrollIntoView` — подскроллить строку в видимую область (`scroll_to_item(..., ScrollStrategy::Nearest)`). *(Реально отправляется адаптерами macOS, Windows и Linux.)*
  - `Action::ShowContextMenu` не требуется — в AccessKit 0.25 он не отправляется ни одним платформенным адаптером; контекстное меню вызывается с клавиатуры (п. 4.4).

### 2.3. Контракт ролей и состояний (совместимость с macOS / Windows / Linux)
В AccessKit 0.25 комбинация `Role::ListBoxOption` + `aria_toggled(...)` **стирает `aria_label` на macOS VoiceOver** и **игнорируется на Windows UIA** при наличии `aria_selected`, а `Role::CheckBox` внутри `Role::ListBox` ломает `AXRows` на macOS и `Selection` на Windows/Linux (т.к. у `CheckBox` флаг `is_item_like == false`). Поэтому действует строгий контракт:

- **Обычный режим списка:**
  - Контейнер `#chat-rows`: **`.role(Role::ListBox)`** (без `aria_label`).
  - Строки (`Chat`, `Archive`, `Community`): **`.role(Role::ListBoxOption)`** + **`.aria_selected(is_open_chat)`** (для `Archive`/`Community` — `false`). **Никогда** не вызывать `.aria_toggled(...)`.
- **Режим мультивыбора (`selecting == true`):**
  - Контейнер `#chat-rows`: переключается на **`.role(Role::List)`** (без `aria_label`).
  - Строки чатов: **`.role(Role::CheckBox)`** + **`.aria_toggled(if checked { Toggled::True } else { Toggled::False })`**. **Не** вызывать `.aria_selected(...)`.
  - Строки `Archive` и `Community` (продолжают рендериться на вкладке «Все» без чекбоксов, открываются по `Enter`): **`.role(Role::Button)`** (без `aria_selected` и без `aria_toggled`, чтобы не оставлять осиротевший `ListBoxOption` внутри `Role::List`).
  - На всех трёх ОС это корректно отдаёт состояние «Отмечено» / «Не отмечено», полное имя строки и `posinset`/`setsize` без пустых `AXRows`/`Selection`.

### 2.4. Внутренние бейджи и элементы внутри строки
В `gpui-pre` обычный `Div` без `.role(...)` не создаёт узла в AccessKit. Поэтому `unread-pill`, `row-send-failed`, `archive-unread`, `folder-badge`, `select-check`, `forum-badge` уже не засоряют дерево.
- Удалить с них мёртвые `.aria_label(...)` (чтобы не вводить в заблуждение при чтении кода), **сохранив** `.id(...)` и `.test_support()` (используются тестами, например `topic_titles_tests.rs`).
- Добавить отсутствующий `.a11y_tag(redact::ARCHIVE)` на свёрнутую полосу `archive-bar` (сейчас есть только на `archive-row`).

### 2.5. Область поиска (`#sidebar-search` и `#search-results`) — паттерн Combobox + `aria_active_descendant_for`
В `third_party/gpui-pre/src/window/a11y.rs:344` единственное ограничение, мешающее использовать `aria_active_descendant` между соседними ветками `#sidebar-search` и `#search-results`, — искусственная проверка `focus_is_ancestor_of_current()`. В самом `accesskit_consumer-0.39.2` (`tree.rs:538-543`) `active_descendant` не требует отношения предок–потомок. Сохранение реального GPUI-фокуса в `Textarea` полностью бережёт IME / dead keys, `Cmd/Ctrl+V`, `Cmd/Ctrl+A`, `Alt/Ctrl+Backspace`, `Cmd/Ctrl+Z` и `FieldMotion` без лишних `FocusHandle` и таб-стопов.

**Требование:**
- **Минимальный патч `third_party/gpui-pre` (~20 строк в `div.rs` + `a11y.rs`, зафиксировать в `QUILL-CHANGES.md`):**
  - Добавить `.aria_active_descendant_for(owner: &FocusHandle)`, который проверяет `window.focused_id() == Some(owner.id)` вместо `focus_is_ancestor_of_current()` и выставляет `TreeUpdate::focus` на этот узел (аналогично обычному `.aria_active_descendant()`).
- **Не разворачивать поиск при проходе `Tab` / `Shift+Tab`:** сейчас в `src/ui/on_screen.rs:308` подписка `InputEvent::Focus => open_search_ui(...)` при любом получении фокуса (включая `Tab`) мгновенно сворачивает папки и заменяет список чатов экраном поиска, из-за чего до `#chat-rows` вообще невозможно дойти по `Tab`.
  - По `Tab` / `Shift+Tab` фокус просто встаёт в поле поиска, **не открывая** панель поиска (список чатов и папки остаются на месте), и следующий `Tab` спокойно идёт дальше к `story-compact` / `#chat-rows`.
  - Панель поиска (`open_search_ui`) открывается только при:
    - клике мышью по полю поиска (`InputEvent::Focus` только при `!window.last_input_was_keyboard()`, плюс существующий `on_click`),
    - хоткее `Cmd/Ctrl+K` (`OpenSearch`) или кнопке поиска в шапке окна,
    - вводе текста (`InputEvent::Change` при непустом запросе),
    - нажатии `Enter` или `Down` в сфокусированном пустом поле поиска (чтобы клавиатурный пользователь мог открыть «Недавние», «Топ контактов» и вкладки без набора текста).
  - При закрытии поиска (`close_search_ui`) фокус возвращается на `focus_chat_list`.
- **Модель фокуса и структуры внутри открытого поиска:**
  - `#sidebar-search` остаётся безымянным `.role(Role::Group)` (без веб-ориентира `Role::Search`, чтобы скринридер не бубнил «поиск, ориентир» при каждом `Tab` и возврате из результатов и не заглатывал `story-compact`; `a11y_tag(PART_SEARCH)` сохраняется). Самому полю `sidebar-search-field` задаётся `.role(Role::SearchInput)`.
  - Реальный фокус остаётся в `search_ui.input` (`Textarea`):
    - Пока `search_highlight == None` (пользователь печатает) — `TreeUpdate::focus` указывает на `Textarea`.
    - Нажатие `Down` / `PageDown` выбирает элемент (`SearchRow`) → выделенная плитка/строка вызывает **`.aria_active_descendant_for(&search_input_focus)`** → скринридер сразу озвучивает `ListBoxOption` (`aria_label`, `posinset`/`setsize`).
    - Любой `InputEvent::Change` (печать, `Backspace`, вставка, IME) или `Up` с первой плитки/строки сбрасывает `search_highlight = None` → `TreeUpdate::focus` автоматически возвращается на `Textarea`.
    - **Защита кеша `AppSlice::Sidebar` от replay старого `ActiveDescendant`:** т.к. `A11y::replay` (`a11y.rs:440-441`) воспроизводит сохранённый `FocusClaim::ActiveDescendant` без перепроверки `window.focused_id()`, на `InputEvent::Blur` (и `InputEvent::Focus`) у `search_ui.input` обязательно сбрасывать `search_highlight = None` (при `Blur`) и вызывать `notify_sidebar(cx)`.
    - Гарантировать уникальность `SearchRow` среди рендерящихся секций (`Chats` / `PublicChats`), чтобы `.aria_active_descendant_for(...)` не вызывался дважды за кадр.
  - Внешний `#search-results` сохраняет `.role(Role::Group)` + `.a11y_tag(PART_RESULTS)`, а **каждая секция результатов** («Частые контакты», «Недавние», «Чаты», «Публичные чаты», «Сообщения», «Ваши каналы», «Похожие каналы», а в `search_media_block` — каждая подсекция по месяцам) оформляется отдельно (с сохранением исходной геометрии 1:1):
    - **Снаружи списка (над/под ним):** визуальный нефокусируемый заголовок секции (`Role::Heading`, стрелки `Down`/`Up` на заголовках **не останавливаются**) и интерактивные кнопки секции («Показать ещё / Свернуть», «Очистить», `search-channels-controls` — сохраняя `#search-channels-joined` внешней колонкой с `search_gap`, вкладки и чипы фильтров — обычные таб-стопы вне `ListBox`).
    - **Контейнер строк секции:** собственный чистый **`.role(Role::ListBox)`** с **`.aria_label(...)`** названия секции (для медиа — `month.title()`, голый `flex_col` без `gap`/padding; для «Частых контактов» вешать прямо на `#search-frequent-strip` с `.aria_orientation(Horizontal)` без новых обёрток) и `.aria_size_of_set(section_len)`, содержащий **только** `Role::ListBoxOption` (1-based `aria_position_in_set` внутри секции, `.aria_active_descendant_for(&search_input_focus)`).
    - **AccessKit Actions на строках `SearchRow`:**
      - `Action::Click` → `open_search_row(row, window, cx)`;
      - `Action::Focus` → `search_ui.input.focus(window, cx)` + `set_search_keyboard(Some(row))` + `reveal_search_row(row)` (+ горизонтальный `top_scroll` для `Top`) + `notify_sidebar(cx)`;
      - `Action::ScrollIntoView` → `reveal_search_row(row)` (+ `top_scroll` для `Top`) + `notify_sidebar(cx)`.
    - **Bounds для скролла:** на внутренний `Role::ListBox` секции вешать вариант `tiles_bounds_recorder` с отдельно сохранённым `heading_bounds` для первой строки (чтобы при скролле вверх на строку 0 заголовок секции по-прежнему вкатывался в viewport).
    - При переходе стрелками через границу секции `TreeUpdate::focus` входит в новый именованный `Role::ListBox`, поэтому скринридер **один раз** объявляет границу секции (*«Публичные чаты, список — …, 1 из 4»*) без пустых остановок на заголовках и без смешивания `Button`/`Heading` с `ListBoxOption`.
- **Кнопка удаления недавнего поиска (`search-recent-remove`, `✕`):**
  - Остаётся только для мыши через существующий API `Button`: **`.role(None).tab_stop(false)`** и без `.accessibility_label(...)` (полностью исключает узел из AccessKit и `Tab`-порядка без переписывания на голый `div`).
  - Удаление недавнего чата с клавиатуры — через **контекстное меню выделенной строки «Недавних»** (`Shift+F10` / `Cmd/Ctrl+\`, пункт «Удалить из недавних», по аналогии с существующим меню в `top_people.rs:189-197`). После удаления выделение переходит на соседнюю строку (или сбрасывается в поле поиска, если «Недавние» опустели). Клавиша `Delete` не вводится.
- **Унификация строк результатов на `SearchRow` (убрать `.tab_index(0)`):**
  - Подключить к `SearchRow` (с `aria_active_descendant_for` и визуальной подсветкой через `chat_search_nav_row`) все основные списки: «Топ контактов» (`top_people.rs`), Недавние / Чаты / Публичные чаты / Сообщения (`search_results.rs`), а также **вкладку «Каналы»** (`channels_tab_block` → `SearchRow::Chat`) и **медиа-вкладки** (`search_media_row` → `SearchRow::Message`), сняв `.tab_index(0)` со всех этих строк; fallback в `activate_first_search_result_in_main` перевести на `self.chat_list.keys.search_order().first()`.
  - Вкладки **`Apps`**, **`Downloads`** и секция публичных историй по тегу (**`story_search_section`**) вынесены в Фазу 2.

---

## 3. Требования к озвучиванию (Accessible Name)

### 3.1. Строка чата (`session_chat_row`)
Чтение строки чата строится **одной плоской строкой `aria_label`** в точном порядке `ChatCell.UpdateAutomation` из Unigram (без выноса полей в `aria_description`), с добавлением недостающих визуальных сигналов Quill (черновик, «печатает…», статус отправки, отмечен как непрочитанный, непрочитанные темы форума, активный видеочат, промо). Построитель текста вынести в отдельный модуль `quill::chat_row_a11y` (симметрично `quill::message_a11y`) для чистых unit-тестов и соблюдения лимита размера файлов (`scripts/check-file-size.sh`).

#### Порядок сегментов в `aria_label`:
1. **Секретный чат / Промо** *(если есть)*:
   - Если `ChatKind::Secret`: `«Секретный чат. »` (`Secret chat. `)
   - Если промо (`promotion`): подпись промо (например, `«Реклама, »` / метка PSA).
2. **Тип чата + Название + Бейдж идентичности + Присутствие**:
   - **Личный / секретный чат:**
     1. Если бот: `«бот, »` (`bot, `)
     2. Название (`«Избранное»` / `Saved Messages` для себя, иначе `title`) + `", "`
     3. Бейдж идентичности (взаимоисключающе, приоритет как в Unigram: **FAKE > SCAM > Premium > Verified**; для «Избранного» не добавляется): `«FAKE»` / `«SCAM»` / `«Premium-аккаунт»` / `«Подтверждённый»` + `", "`
     4. Если обычный пользователь онлайн (не бот, не «Избранное»): `«в сети, »` (`online, `)
   - **Группа / Форум / Канал:**
     1. Тип: `«Канал, »` (`Channel, `), `«Форум, »` (для форума) или `«Группа, »` (`Group, `)
     2. Название (`title`) + `", "`
     3. Бейдж идентичности (`FAKE` / `SCAM` / `Premium-аккаунт` / `Подтверждённый`) + `", "`
     4. Если идёт голосовой/видеочат: `«Идёт видеочат, »`
3. **Закреплён** *(если закреплён в текущем списке)*:
   - `«Закреплён, »` (`Pinned, `)
4. **Непрочитанные**:
   - Форум с `unread_topics > 0`: `«{N} непрочитанных тем, »` (по `forum.unread_topics`, а не `chat.unread_count`).
   - Иначе если `unread_count > 0`: `«{N} новых сообщений, »` (`{0} new message(s), `, со склонением).
   - Иначе если `is_marked_as_unread`: `«Отмечен как непрочитанный, »`.
5. **Непрочитанные упоминания** *(если `unread_mention_count > 0`)*:
   - `«{N} упоминаний, »` (`{0} mention(s), `, со склонением).
6. **Непрочитанные реакции** *(если `unread_reaction_count > 0`)*:
   - `«Новая реакция, »` (`New reaction, `).
7. **Без звука** *(если уведомления отключены)*:
   - `«Без звука, »` (`Muted, `).
8. **Содержимое превью** *(взаимоисключающе, как на экране)*:
   - Если промо-объявление (`announced`) -> текст объявления.
   - Иначе если есть живая активность (`activity`) -> текст активности (`«печатает…»`, `«Иван записывает голосовое…»`).
   - Иначе если есть черновик (`draft`) -> `«Черновик ответа: {текст}»` / `«Черновик: {текст}»` (или без двоеточия, если текст пуст).
   - Иначе если чат пустой (нет последнего сообщения): `«История очищена»` (как в Unigram `HistoryCleared`, если история была очищена).
   - Иначе если **секретный чат (`ChatKind::Secret`)**: **текст и сводка последнего сообщения НЕ включаются** (правило приватности Unigram; переход сразу к п. 9).
   - Иначе (последнее сообщение):
     - Если форум без тем / загрузка / ошибка -> `«Загрузка тем…»` / `«Не удалось загрузить темы»` / `«Нет тем»`.
     - Иначе префикс отправителя (когда показывается на экране: `«Вы: »`, `«{Имя}: »`; для форума с активным топиком — `«Тема {топик}, »` перед отправителем/текстом, без двойных двоеточий) + сводка/текст сообщения (с типом медиа, как в Unigram `Automation.GetSummary` и `message_a11y.rs`) + `", "`.
9. **Статус отправки и дата/время** *(в конце, в читаемом формате Unigram `Locale.FormatDateAudio`: «сегодня в 14:30», «вчера в 09:10», «12 дек в 18:00»)*:
   - Для исходящего последнего сообщения (если нет черновика/промо/активности):
     - `RowStatusIcon::Sending` -> `«Отправляется»`
     - `RowStatusIcon::Failed` -> `«Ошибка отправки, {дата/время}»`
     - `RowStatusIcon::Sent` -> `«Отправлено {дата/время}»` (`Sent {0}`)
     - `RowStatusIcon::Read` -> `«Прочитано {дата/время}»`
   - Для входящего: `«Получено {дата/время}»` (`Received {0}`).

*Не включаются в озвучивание строки (как в Unigram):* кольцо активной истории и теги папок.

**Примеры итоговой строки:**
- Группа:
  > «Группа, Команда дизайна, Закреплён, 3 новых сообщения, 1 упоминание, Новая реакция, Без звука, Алиса: Фото, Посмотрите макет, Получено сегодня в 14:30»
- Личный чат с черновиком:
  > «Иван Петров, в сети, Черновик: Привет, созвонимся в…»
- Секретный чат:
  > «Секретный чат. Олег, в сети, Отправлено сегодня в 14:25» *(превью скрыто)*
- Избранное:
  > «Избранное, Вы: Привет мир, Отправлено вчера в 09:10»

### 3.2. Строка «Архив» и открытый архив
- **Полная строка (`archive-row`)**: `Role::ListBoxOption`,
  - `aria_label`: `«Архив»` + (если есть непрочитанные) `«, {N} непрочитанных чатов»` + `«, {summary.text()}»`.
- **Свёрнутая полоса (`archive-bar`)**: `Role::ListBoxOption`, `.a11y_tag(redact::ARCHIVE)`,
  - `aria_label`: `«Архив»` + (если есть непрочитанные) `«, {N} непрочитанных чатов»`.
- При открытии архива контейнер `#chat-rows`, как и в Unigram (см. п. 2.2), остаётся безымянным `ListBox` без динамического `aria_label`; выход из архива по `Escape` возвращает выделение на строку «Архив».

### 3.3. Строка свёрнутого сообщества (`community-row`) и баннер сообщества
- **Строка (`community-row`)**: `Role::ListBoxOption`,
  - `aria_label`: `«Сообщество, {Название}»` + (при наличии непрочитанных) `«, {N} непрочитанных»` + (при упоминаниях) `«, есть упоминания»` + `«, {summary.joined_names()}»` + (если есть дата) `«, {дата/время}»`.
- **Баннер режима сообщества (`community-mode-banner`)**: кнопке `community-mode-clear` (сейчас `.label("✕")`) добавить `.accessibility_label(tr(keys::Q_CHATLIST_SHOW_ALL_CHATS))`.

### 3.4. Вкладки папок (`folder_tabs` и `folder_rail`)
- Контейнер: `Role::TabList`, `aria_label`: «Папки с чатами» (как в Unigram `Chat Folders`; для `folder-tabs` нужно пробросить `.aria_label(...)` в `gpui_component::tab::TabBar` -> `gpui_base::Tabs`), `aria_orientation`: `Horizontal` (сверху) / `Vertical` (слева).
- Вкладки (`Role::Tab`, `aria_selected`, `posinset`/`setsize`):
  - `aria_label`: `«{Название папки}»` + при наличии бейджа `«, {N} непрочитанных чатов»` + (если все непрочитанные в папке без звука) `«, без звука»`.
- Кнопка меню всех папок (`folder-tabs-more`): добавить `.accessibility_label(...)` («Все папки»), `.tooltip(...)`, `.aria_has_popup(HasPopup::Menu)`.
- Кнопка настроек папок (`folder-manage`): сохранить существующий `accessibility_label`.

### 3.5. Лента историй (`stories_strip_ui.rs`)
- **Компактная стопка (`story-compact`)**:
  - `Role::Button`, реальный `FocusHandle` с `tab_stop(true)` (без `.aria_expanded(false)`), `.aria_label(...)`: `«Истории, {N}»` (и при наличии непросмотренных — `«, есть непросмотренные»`). *(Имеет `.overflow_hidden()`, поэтому фокус-кольцо — inset.)*
- **Развёрнутая лента (`story-tray`)**:
  - Контейнер `#story-tray`: `Role::ListBox`, `.aria_orientation(Horizontal)`, `.aria_label(«Истории»)` (как в Unigram `Stories`), `.aria_size_of_set(...)`, один `FocusHandle` (`focus_story_tray` в `StoryStripState` внутри `OnScreen`, убрать `.tab_index(0)` с каждой плитки; рисовать явную inset-подсветку активной плитки при клавиатурном фокусе, т.к. у `#story-tray` стоит `.overflow_hidden()`).
  - `ChatListItem::StoryStrip` **остаётся внутри `v_virtual_list`** (сохраняя elastic pull и тесты `stories_pull_ui_tests.rs`), но закрываются две гонки фокуса:
    1. При **клавиатурном** раскрытии с `story-compact` (`ClickEvent::Keyboard` или `cx.reduce_motion()`) вызывать `expand_in_place()` (`scroll_top = 0.`), чтобы `StoryStrip` гарантированно попадал в видимый `range` первого кадра и `keyboard_home` не сбрасывал фокус в `composer`; при клике мышью (`ClickEvent::Mouse`) сохранять плавную анимацию `pull.expand(now)`.
    2. При сворачивании ленты скроллом (`stories_pull_ui.rs:73-75`), если фокус был на `focus_story_tray`, явно переводить фокус в `focus_chat_list` (или `story-compact`), не отдавая его в `keyboard_home`.
  - Каждая плитка: `Role::ListBoxOption`, `aria_position_in_set`, `aria_active_descendant()` на текущей плитке, `aria_label`: `«Моя история»` / `«Моя история, добавить историю»` / `«История от {Имя}»` (+ статус: непросмотренная / близкие друзья / загружается / ошибка).

### 3.6. Поиск (`search_ui`)
- Поле поиска (`sidebar-search-field`): `Role::SearchInput`, `aria_label` («Поиск чатов и сообщений»), кнопка закрытия `search-clear` уже имеет `accessibility_label`.
- Вкладки поиска (`search_tab_strip`): перевести с кнопок-переключателей на `gpui_base::Tabs` (`Role::TabList` + `Role::Tab`, `aria_selected`, стрелки `Left`/`Right`, автоскролл к сфокусированной вкладке):
  - перенести существующие визуальные стили `filter_chip` (`flex_none()`, размеры/отступы, цвета normal/hover/active/`secondary_active`, `focus_ring_visible`) на `gpui_base::Tab`;
  - при клике мышью (`ClickEvent::Mouse`) в `pick_search_tab` возвращать фокус в `search_ui.input`, чтобы клик по вкладке не гасил `FieldMotion` и не прятал каретку в поле поиска (при клавиатурном `Enter`/`Space` фокус остаётся на вкладке).
- Чипы фильтра сообщества (`chat_search_bar.rs:698`): сохранить визуальный `"✓ "` (без изменения внешнего вида), а для скринридера задать чистое `.accessibility_label(name)` + `.toggled(selected == Some(id))`.
- Заголовки секций результатов («Недавние», «Чаты», «Публичные чаты», «Сообщения», «Ваши каналы», «Похожие каналы»): нефокусируемый `Role::Heading` (лежит **снаружи** `Role::ListBox` своей секции), а название секции задаётся на `aria_label` её `Role::ListBox` (см. п. 2.5) — скринридер объявляет секцию один раз при входе.
- Строки результатов (`SearchRow`): `Role::ListBoxOption` с `.aria_active_descendant_for(&search_input_focus)` и плоским `aria_label` без дублирования названия секции на каждой строке:
  - **«Частые контакты» (`SearchRow::Top`)**: `{Имя}[, в сети][, {N} новых сообщений]` (для себя — `«Избранное»`).
  - **Недавние / Локальные чаты / Публичные чаты / Каналы (`SearchRow::Chat`, `SearchRow::PublicChat`)**: `[тип, ]{Название}[, FAKE/SCAM/Premium-аккаунт/Подтверждённый][, {превью}]` *(для секретного чата превью скрывается)*.
  - **Найденные сообщения (`SearchRow::Message`)**: `«Сообщение в {Название чата}, {превью}[, {дата/время}]»` *(сейчас дата теряется в `search_ui/mod.rs:100`, добавить!)*.
- **Строки медиа-вкладок (`search_media_row` в `tab_results.rs:237`)**: добавить дату в `aria_label` (`«{label}, {chat_title}[, {дата/время}]»`).

### 3.7. Панель мультивыбора (`chat_select_bar`), шапка сайдбара и работа `.tooltip(...)` в `gpui-component`
- **Фикс `.tooltip(...)` в `third_party/gpui-component` (`button.rs:807-812, 888-893` и унификация с `toggle.rs:177-184`, модель W3C AccName + Chromium Views, пригодная для апстрима без правок `gpui`):**
  1. Если у `Button` нет `accessibility_label`, нет `label` и `children.is_empty()` — использовать непустой `tooltip` как fallback для `accessibility_label`, а `description` не задавать (сразу чинит безымянные иконочные кнопки с одним `.tooltip(...)`).
  2. Иначе прокидывать `tooltip` в `aria_description` только если не задан явный `aria_description` (собственное поле на `Button`) и `tooltip.trim()` (без учёта регистра) отличается от `accessibility_label` / `label` (убирает эхо `"X, кнопка, X"` на всех иконочных кнопках с тултипом: `main-menu`, `lock-app`, `search-clear`, `select-*`, `folder-tabs-more`).
- `#select-bar`: `Role::Toolbar`, `aria_label`: «Действия с выбранными чатами».
- Счётчик: локализовать строку `"{count} selected"` (`select_bar.rs:190`, использовать краткую форму вроде `"{count} выбрано"`, чтобы не обрезалась при минимальной ширине сайдбара 240 px).
- Все 6 иконочных кнопок (`select-pin`, `select-read`, `select-mute`, `select-archive`, `select-more`, `select-cancel`): добавить динамические `.accessibility_label(...)` (по `SelectionFacts`) и `.aria_has_popup(HasPopup::Menu)` для `select-more`.
- Кнопка главного меню (`main-menu`): без `.aria_expanded(...)` и без лишнего `HasPopup::Menu`; при наличии непрочитанных на других аккаунтах добавлять статус прямо в `accessibility_label` («Главное меню, есть непрочитанные в других аккаунтах», иначе просто «Главное меню»).
- Кнопка прокси (`proxy_shield_button`): включать состояние подключения прямо в `accessibility_label` («Настройки прокси, включён» / «Настройки прокси, подключение…»), а не прятать в `aria_description`.
- Карточка подсказки (`suggestion-body` в `suggestions_block.rs:185-204`): добавить `.tab_index(0)` и `.focus_ring_visible(cx.theme())` строго внутри `.when(!phone_check, ...)` (не оборачивая кнопки «Да/Нет»).
- **Пустое состояние (`chat_list_empty`, включая пустой Архив):** кнопка действия остаётся в обычном порядке `Tab`, а пустой `#chat-rows` не принимает `Tab` (см. п. 2.2). Динамические статусы загрузки/подключения/пустых результатов поиска, которым по логике нужен `aria_live`, полностью вынесены в Фазу 2.

---

## 4. Клавиатурная навигация и исправление багов фокуса (Фаза 1)

### 4.1. Порядок `Tab` / `Shift+Tab` в сайдбаре
*(При включённой вертикальной рейке папок слева `folder-rail` + `folder-manage` идут первыми до `main-menu` — естественный порядок слева направо.)*

1. Кнопка главного меню (`main-menu`)
2. Кнопка блокировки (`lock`, если есть)
3. Вкладки `list-tabs` (Чаты / Контакты / Звонки — **1 таб-стоп**, стрелки `Left`/`Right`)
4. Кнопка прокси (`proxy`, если есть)
5. Карточка подсказки (`suggestion-body`, если показана) и её кнопка скрытия
6. Папки сверху (`folder-tabs` — **1 таб-стоп**, стрелки `Left`/`Right`) + кнопки `folder-tabs-more` / `folder-manage` (если показаны) + баннер сообщества (`community-mode-clear`) / полоса новых чатов папки (`folder_new_chats_bar`)
7. Поле поиска (`sidebar-search-field`) — при открытом поиске отсюда же стрелками `Down`/`Up`/`Left`/`Right`/`PageUp`/`PageDown` перемещается `aria_active_descendant_for` по «Частым контактам» и секциям результатов, без ухода реального фокуса из поля ввода
8. Кнопка компактной стопки историй (`story-compact`) **или** кнопка добавления истории **или** кнопка закрытия поиска (`search-clear`)
9. Панель мультивыбора (`select-bar`, если активна)
10. *(Если поиск открыт)* Вкладки поиска (`search_tab_strip`, 1 таб-стоп) → чипы фильтров (если есть) → *(при пустом запросе: «Показать ещё», «Очистить»)* → *(«Загрузить ещё» / «Показать ещё каналы», если есть)*
11. *(Если поиск закрыт)* *(если развёрнута лента историй — 1 таб-стоп)* → **`#chat-rows` (`focus_chat_list`, 1 таб-стоп)** → *(полоса `agent_connected_strip`, если показана)* → далее область чата.

### 4.2. Клавиши внутри списка чатов (`focus_chat_list` в фокусе)
| Клавиша | Обычный режим | Режим мультивыбора |
|---|---|---|
| `Down` / `Up` | Смещает выделение на 1 строку, скроллит, обновляет `aria_active_descendant()`. Чат не открывается. | То же самое. |
| `PageDown` / `PageUp` | Смещает на экран строк, скроллит, обновляет `aria_active_descendant()`. | То же самое. |
| `Home` / `End` | Первая / последняя строка, скролл, `aria_active_descendant()`. | То же самое. |
| `Enter` | Открывает выделенную строку (чат, архив, сообщество); если не выбрана — первую. | Переключает чекбокс выделенного чата (для `Archive`/`Community` — открывает). |
| `Space` | **Пропускается** (`cx.propagate()`), чтобы не конфликтовать с глобальными `ViewerQuickLook` / `StoryTogglePause`. | Переключает чекбокс выделенного чата. |
| `Cmd/Ctrl + Enter` | Открывает выделенный чат в новом окне (зеркалит `Cmd/Ctrl+Click`). | Неактивно. |
| `Shift + F10` и `Cmd/Ctrl + \` | Открывает контекстное меню **выделенной строки** (`Chat`, `Archive`, `Community`). | Неактивно (или меню строки). |
| `Escape` | Закрыть меню → выйти из архива/сообщества (с возвратом выделения на строку архива/сообщества) → вернуться в открытый чат → вкладка «Все». | **Выйти из режима мультивыбора** (слой в `ESC_LAYERS`, `src/ui/esc_stack.rs` — работает даже из `#select-bar` и области чата; если фокус был в сайдбаре, оставлять/возвращать его на `focus_chat_list`). |

### 4.3. Переходы фокуса и защита от «дрожания мыши»
- **Открытие чата из списка (`Enter` или клик):** текущее поведение `focus_opened_chat` (`src/ui/chat_list_keys.rs:506-512`) в Фазе 1 **не меняется** (если есть поле ввода — фокус уходит в `composer`, иначе остаётся на месте).
- **Закрытие чата (`Escape` или кнопка «Назад»):** фокус возвращается на `focus_chat_list`, выделение и `aria_active_descendant()` ставятся на строку закрытого чата.
- **Мышь поверх списка (`chat_list_pick.rs`):** сбрасывать клавиатурное выделение только после реального сдвига курсора (>3–4 px), чтобы случайное микродвижение трекпада не сбивало выделение и `aria_active_descendant`.

### 4.4. Контекстные меню и клавиатурные альтернативы
- `MenuFocus::settle()` (`context_menu_keys.rs`) **уже** сохраняет фокус, ловит стрелки/Escape и возвращает фокус обратно после закрытия.
- Хоткеи контекстного меню во всех точках Фазы 1: **`Shift + F10`** и **`Cmd/Ctrl + \`** (аппаратная клавиша `Menu` на Win/Linux в Фазе 1 не добавляется).
- Что нужно доделать:
  1. При фокусе на `#chat-rows` по `Shift+F10` / `Cmd/Ctrl+\` открывать меню **текущей выделенной строки** (`ListRow::Chat`, `ListRow::Archive`, `ListRow::Community`), а не только `open_chat_id()`.
  2. Вычислять позицию якоря меню рядом с выделенной строкой (по смещению скролла и накопленной высоте `items` в `v_virtual_list` или из bounds видимых строк), а не в случайном углу окна.
  3. **Чипы форума (`topic_titles.rs`):** доступ с клавиатуры к быстрому переходу в последний непрочитанный топик / повтору загрузки тем — через пункты контекстного меню строки форума (без добавления внутренних таб-стопов в каждую строку).
  4. Поддержать `Shift+F10` / `Cmd/Ctrl+\` на:
     - сфокусированной вкладке папки (`folder_tabs` / `folder_rail`, вешать непосредственно на `Tab`),
     - плитке истории в `#story-tray`,
     - выделенной плитке «Частых контактов» (`top_people`, где контекстное меню уже существует),
     - выделенной строке **«Недавних»** в поиске (добавить пункт «Удалить из недавних»).

### 4.5. Папки (`folder_tabs` и `folder_rail`) и истории (`stories_strip`)
- **Автоскролл сфокусированной вкладки в `gpui_base::Tabs` (`third_party/gpui-base/src/tabs.rs:389-448`):** добавить опциональный callback `on_focus_tab(index)` (или привязку `ScrollHandle`, ~10 строк в `tabs.rs`, где уже вычисляется целевой `target` при навигации стрелками) — это разом чинит клавиатурный подскролл сразу для **`folder_tabs`**, **`folder_rail`** и **`search_tab_strip`**.
- **`folder_rail` (вертикальная рейка):** перевести внутренний `#folder-rail-scroll` (оставив внешний `#folder-rail` и `folder-manage` снаружи `TabList`) на `gpui_base::Tabs::new("folder-rail-scroll").axis(Axis::Vertical)` + `gpui_base::Tab` (нативный roving tabindex, `Up`/`Down`/`Home`/`End`, `Enter`/`Space`, `aria_orientation(Vertical)`, `posinset`/`setsize`, автоподскролл к сфокусированной папке), полностью сохранив визуал: `hover_fill`/`active`/inset `focus_ring_visible` и геометрию `.relative().flex_col().flex_none().w_full().py(px(8.)).gap(px(4.))` для бейджа и активной полоски.
- **`stories_strip`:** `story-compact` получает фокус по `Tab`, при клавиатурном `Enter`/`Space` вызывает `expand_in_place()` (при клике мышью — сохраняет плавную анимацию `pull.expand(now)`) и переводит фокус в `focus_story_tray`; внутри `#story-tray` работают `Left`/`Right`/`Home`/`End` со сдвигом `stories.strip.scroll` до рендера (чтобы активная плитка всегда была в видимом окне и получала `.aria_active_descendant()`), `Enter`/`Space` для открытия, `Escape` для сворачивания с возвратом фокуса.

### 4.6. Скрытый сайдбар и drawer-режим (`sidebar_view.rs`)
1. **`FocusSidebar` (`Cmd/Ctrl+Alt+1`)**: если сайдбар скрыт или в drawer-режиме закрыт, сначала раскрывать сайдбар/drawer, и затем переводить фокус на `focus_chat_list` (иначе `keyboard_home` мгновенно отбрасывает фокус обратно в `composer`).
2. **`ToggleSidebar` / кнопка `sidebar-toggle`**: при открытии сайдбара/drawer переводить фокус в `focus_chat_list`; при закрытии — возвращать фокус в чат (как уже делает `release_sidebar_focus`).
3. **`sidebar_peek_held`**: добавить проверку `self.focus_sidebar.contains_focused(window, cx)` **только при `window.last_input_was_keyboard() || self.screen_reader_on(window)`**, чтобы выехавший сайдбар не закрывался во время клавиатурной/скринридерной навигации, но и не залипал после обычных кликов мышью.
4. **Drawer `DismissLayer` (`Peek::Held`)**: включить существующий `DismissLayer::focus_trap` с **отдельным `FocusHandle`** для drawer-слоя (не передавая туда `self.focus_sidebar`, чтобы не отслеживать его дважды за кадр), чтобы `Tab` не уходил сквозь затемнение в скрытый чат.

---

## 5. Фаза 2 (вынесено за пределы первой итерации)

1. **`aria_live` в `gpui-pre` и живые объявления / динамические статусы:**
   - Добавить `.aria_live(accesskit::Live)` в `third_party/gpui-pre` (учитывая, что в AccessKit 0.25 `Role::Status`/`Role::Alert` не включают `Live` автоматически, а на macOS/Windows события срабатывают при изменении `label`/`name` узла со стабильным `NodeId`).
   - Подключить к `Live::Assertive` статус подключения (`Waiting for network` / `Connecting` / `PaneMode::Connecting`), к `Live::Polite` — тосты-подтверждения (`StatusNote`), смену папки хоткеем, счётчик мультивыбора, статусы загрузки/пустого поиска («Ничего не найдено», «Поиск…», «Не удалось выполнить поиск», квота постов) и полосу агента (`agent-connected-label`).
   - **Не объявлять** фоновые входящие сообщения, изменение счётчиков в нефокусных строках и мигание «печатает…».
2. **Перевод фокуса при открытии read-only чатов, каналов и форумов (`focus_opened_chat`):**
   - Проработать совместно с областью разговора и колонкой топиков форума: перевод фокуса в `history_focus` для каналов/ограниченных чатов без поля ввода и в список топиков для форума до выбора темы (с учётом `keyboard_home` и 1-колоночного режима).
3. **Доступность поповера главного меню (`main_menu_grid.rs`) и `chat_preview_overlay` + `Alt+Enter`:**
   - В `main_menu_grid.rs` перевести навигацию стрелками по плиткам на `aria_active_descendant_for`, убрать лишние 14 `.tab_index(0)` и добавить бейдж непрочитанных в `aria_label` плитки аккаунтов.
   - Для `chat_preview_overlay` добавить `FocusHandle`, `FocusTrapElement`, `Role::Dialog`, читаемые строки сообщений и возврат фокуса по `Escape`, после чего подключить `Alt+Enter` на выделенной строке списка чатов.
4. **Вкладки сайдбара `Contacts` и `Calls`:**
   - Проработать по тем же паттернам (`ListBox` + `aria_active_descendant`, `Action::Click` / `Focus` / `ScrollIntoView`, контекстные меню).
5. **Глобальные landmarks окна и межпанельная навигация:**
   - `Role::Main` на области разговора, `Role::Complementary` на `#side-panels`, возможно `F6` / `Shift+F6` — отдельным документом по главному экрану.
6. **Хвосты низкого приоритета:**
   - Клавиатурная модель `SearchRow` для вкладок поиска `Apps`, `Downloads` и секции публичных историй по тегу (`story_search_section`), аппаратная клавиша `Menu` (`VK_APPS` / `XKB_KEY_Menu`) в `gpui-pre`, клавиатурный ресайз сайдбара (`sidebar_resize_handle`).

---

## 6. Инженерные ограничения репозитория (`quill/AGENTS.md`)

- Новые `FocusHandle` (`focus_chat_list`, `focus_story_tray`) хранить в `OnScreen`, не на `QuillApp` (`scripts/check-screen-state.py`).
- Все `on_focus_in` / `on_focus_out`, читающие состояние сессии (`open_chat_id()` и др.), выполнять через `defer_screen_in` + `in_window_scope(None, ...)` (`scripts/check-window-scope.py`).
- Построитель `aria_label` строки чата вынести в отдельный модуль `quill::chat_row_a11y` (`scripts/check-file-size.sh`).
- Никаких новых stage-флагов, `unwrap`/`expect`/`panic!` и `RefCell::borrow()` (`check-implicit-state.py`, `check-stage-enums.py`, `check-refcell-borrows.py`).
