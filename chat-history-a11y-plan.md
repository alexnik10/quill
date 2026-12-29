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
     - `Tab` / `Shift+Tab` внутри истории проходят **только по интерактивным элементам текущего сфокусированного сообщения** (существующие контролы — фото/плитки альбома, файлы, аудио, реакции, кнопки бота, `link-preview`, копирование кода, fact-check — уже на Этапе 1, плюс инлайн-ссылки и спойлеры внутри текста на Этапе 3; hover-кнопки `CornerActions` в `Tab` не мешают), а на границе выходят наружу к видимым кнопкам перехода (`jump-to-latest`, `@`, ❤️, 📊) и композеру или назад к шапке — привычно как в Unigram;
     - **`←` / `→` на альбоме (`HistoryRow::Album`)** (Этап 3) листают **только плитки альбома** (фото/видео/файлы), останавливаясь на границах альбома (не выкидывая в композер); на обычных не-альбомных сообщениях `←`/`→` ничего не делают;
     - **`↑` / `↓`** в любой момент (даже если фокус стоит на кнопке/фото/ссылке внутри сообщения) возвращают фокус на `history_focus` и переходят на соседний элемент списка;
     - **`Enter` / `Space` / `Shift+F10`** действуют на текущий элемент (само сообщение, разделитель даты или конкретное фото альбома / ссылку / кнопку / реакцию); `Escape` сохраняет обычное поведение `CancelSearch` (закрыть верхний слой, иначе закрыть чат).
2. **Структурированное «веб-подобное» поддерево сообщения (`Role::Document`) — для режима обзора**:
   - Внутри текущего сфокусированного `ListItem` (лениво, только когда активна доступность `window.is_a11y_active()`) строится семантическое AccessKit-поддерево (`Role::Document`): заголовки с уровнем (`Heading` + `aria_level`), абзацы (`Paragraph`/`Label`), кликабельные ссылки (`Link` + `Action::Click`), списки (`List`/`ListItem`), цитаты (`Blockquote`), блоки кода (`Code`), таблицы (`Table`/`Row`/`Cell`), кнопки и чекбоксы (`Button`, `CheckBox`).
   - Для **NVDA (Windows)** пишется небольшое дополнение (`appModules/quill.py`) с `BrowseModeTreeInterceptor`, которое позволяет перевести фокус в **режим обзора только по тексту и структуре выбранного сообщения** — как в браузере (`↑/↓` по строкам, `Ctrl+←/→` по словам, `H`/`1`–`6`, `K`, `L`/`I`, `Q`, `T`, `B`, `NVDA+F7`, `Enter` по ссылкам и кнопкам), без использования WebView/Electron.
   - Та же самая структура одновременно улучшает работу без плагинов в **JAWS** (Touch Cursor + опционально скрипт с Virtual Viewer), **Windows Narrator** (Scan Mode), **macOS VoiceOver** (`VO+Shift+Down`) и **Linux Orca**.

### Единый источник правды (`MessageDoc`)
Чтобы не поддерживать две расходящиеся реализации (отдельно плоский текст в `message_a11y.rs` и отдельно AccessKit-узлы в UI), вводится общая промежуточная модель `MessageDoc` (семантическое дерево сообщения):
- из `MessageDoc` генерируется **`aria_label`** на `ListItem` (для быстрого чтения `↑/↓` на всех скринридерах без молчания и без «группа, N элементов»);
- из того же `MessageDoc` строится **дочернее AccessKit-поддерево `Role::Document`** (для режима обзора и нативных курсоров).

### Производительность (нулевой оверхед без скринридера)
- Построение `MessageDoc` и AccessKit-поддерева `Role::Document` гейтится по `self.slices.window.a11y_active` (`window.is_a11y_active()`). Когда скринридер / AT не запущены, GPUI не строит AccessKit-дерево и не вызывает `a11y_synthetic_children` — `MessageDoc` вообще не создаётся.
- Даже при активном `a11y_active` подробное поддерево `Role::Document` строится **только для сфокусированного сообщения** (или с кэшированием по `MessageId`), а не для всех 20–30 видимых строк сразу.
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

### Этап 1. Каркас списка, Tab-фокус и навигация по истории (отдельный PR)
Цель: `Tab` / `Shift+Tab` стабильно идут `Шапка → История → [контролы текущего сообщения] → видимые jump-to-latest/@/❤️/📊 → Композер` (и в Classic, и в дефолтном Floating), `Tab` проходит **только по существующим интерактивным контролам текущего сообщения** (без hover-кнопок и без перескока на соседние строки), история — строгий `Role::List → Role::ListItem` (сообщения, даты и плашка непрочитанных), работают клавиатура, фокус-кольцо и контекстное меню (включая AI-пересказ).

- [ ] **Tab-стоп на истории и порядок в Floating**:
  - Поменять `history_focus` в [`src/ui/message_state.rs`](src/ui/message_state.rs) с `cx.focus_handle()` на `cx.focus_handle().tab_stop(true)` (проверить создание и в `chat_window/slot.rs`).
  - Порядок `Tab` в Floating-режиме через **stateless `div()` (строго без `.id(...)`)**, чтобы не ломать layout и не автосоздавать скрытые `FocusHandle` (в [`third_party/gpui/src/elements/div.rs`](third_party/gpui/src/elements/div.rs) `.tab_group().tab_index(N)` на `Stateful<Div>` ставит `focusable = true, tab_stop = true` и создаёт фантомный таб-стоп, а stateless `div()` вызывает `window.with_tab_group(Some(N), ...)` без `FocusHandle`):
    - в [`src/ui/app_slice/floating_column.rs`](src/ui/app_slice/floating_column.rs): внутрь `column` (`Stateful<Div>`) положить stateless `div().tab_group().tab_index(0).relative().size_full()`; на уже существующий stateless `div()` вокруг `rows` повесить `.tab_group().tab_index(1)`; внутрь `top` (`conversation-top-bars`) вокруг `header.slice` + `header.painter` положить stateless `div().tab_group().tab_index(0).size_full()`; на уже существующий stateless `pill_box()` внутри `lane("conversation-composer-lane")` повесить `.tab_group().tab_index(2)` — так не трогается `.absolute()`-позиционирование на `lane` (`media_panel` не нужен: `panel_painter()` без таб-стопов, сама медиапанель внутри `SliceKind::Composer`);
    - в [`src/ui/shell_layout/view.rs`](src/ui/shell_layout/view.rs): внутри `row` (`div().id("side-panels")`) обернуть `panels` в stateless `div().flex().flex_1().min_w_0().size_full().when(is_floating, |d| d.tab_group().tab_index(1)).children(panels)` — покрывает все 5 веток `PanelPane` (не ломая `Fill`/`Over`) и оставляет Classic-режим полностью нетронутым;
    - проверить фокусируемые сиблинги после `floating_column` (`peek` в [`shell_layout/view.rs`](src/ui/shell_layout/view.rs) и [`connection_pill`](src/ui/app_render/mod.rs), плюс оверлеи `477–536`), т.к. по [`TabStopPath`](third_party/gpui/src/tab_stop.rs) любые негруппированные `[0]` сортируются раньше `[0, 0, 0]`. Так в Floating-режиме сохранится порядок `Sidebar → Header → History → Composer → InfoPanel` без изменения z-order.
- [ ] **Изоляция `Tab`-стопов в завендоренном [`third_party/gpui`](third_party/gpui) (без правки ~40 виджетов)**:
  - Реализовать подавление таб-стопов **внутри `TabStopMap`** ([`third_party/gpui/src/tab_stop.rs`](third_party/gpui/src/tab_stop.rs)): счётчик `skip_depth: usize` + `TabStopOperation::{SkipStart, SkipEnd}` (воспроизводимые в `TabStopMap::replay` для кэшированных `AppSlice`-вьюх), а в `TabStopMap::insert` писать `tab_stop: focus_handle.tab_stop && self.skip_depth == 0` (**не** пропуская `insert` и **не** мутируя `FocusHandle::tab_stop(false)`, чтобы `by_id` находил позицию при `Tab` с кликнутого контрола).
  - Пробросить `Window::with_skip_tab_stops` и `.skip_tab_stops(bool)` на `Div` (`src/window.rs`, `src/elements/div.rs`), зафиксировать в `third_party/gpui/QUILL-CHANGES.md`. Т.к. `third_party/gpui` не входит в Cargo workspace Quill и его собственные тесты не гоняются в CI (см. `QUILL-CHANGES.md`), всё покрытие `.skip_tab_stops` (вложенность, `TabStopMap::replay` на кэшированном `AppSlice::Conversation`, `Tab` с кликнутого контрола в подавленном поддереве) пишется как поведенческие тесты в `src/ui/` (по аналогии с `aria_active_descendant_for` из `#1771`).
  - В обёртке строки оставлять внутренние таб-стопы включёнными **только для текущей сфокусированной строки И только пока фокус внутри истории** (`row_focused && history_focus.contains_focused(window)`), а на всех остальных видимых строках (и когда фокус снаружи истории) ставить `.skip_tab_stops(true)`.
  - При клике ЛКМ по строке или контролу внутри строки (`.capture_any_mouse_down` на обёртке строки строго при **`event.button == MouseButton::Left`**, игнорируя и среднюю, и правую кнопку мыши, **без** `stop_propagation`/`prevent_default`/`window.focus`, и вызывая `notify_conversation` только при реальной смене) тихо обновлять `chat_ui.focus = Row(id)` (визуальное фокус-кольцо не появляется, т.к. `last_input_was_keyboard() == false`, как в списке чатов) — тогда последующий `Tab` пойдёт по контролам именно этой строки, а `↑`/`↓`/`PageUp`/`PageDown` плавно стартуют прямо от неё.
  - На hover-кнопках `CornerActions` ([`src/ui/history/row_hover.rs`](src/ui/history/row_hover.rs)) всегда ставить `.skip_tab_stops(true)` — чтобы `Tab`-цикл сообщения был детерминированным и не зависел от положения курсора мыши (в AccessKit при `tree_wanted` они остаются).
- [ ] **Границы `Role::List` и `history_focus` в `MessageScroller` и `history_message_list.rs`**:
  - В [`third_party/gpui-component/src/message_scroller.rs`](third_party/gpui-component/src/message_scroller.rs) добавить один минимальный хук `with_viewport(impl FnOnce(Stateful<Div>) -> Stateful<Div> + 'static)` (в стиле `with_jump_button_renderer`; зафиксировать в `third_party/gpui-component/QUILL-CHANGES.md`), чтобы повесить `track_focus(&history_focus)`, `Role::List`, `aria_label`, `on_key_down` и `ShowContextMenu` прямо на `viewport` (переопределив его дефолтный `Role::Log`; без вызова `with_viewport` сохраняется `Role::Log` для [`pinned_messages/view.rs`](src/ui/pinned_messages/view.rs)).
  - С внешнего `div().id(id)` в [`history_message_list.rs`](src/ui/conversation/history_message_list.rs) снять `.role(Role::Log)`, `.aria_label(...)`, `.track_focus(...)` и `.on_key_down(...)`, оставив снаружи `.capture_any_mouse_down` (`end_landing` / `cancel_unread_seek`) и middle-click autoscroll; проверить grep-ом тесты и `ui_driver` на поиск `"session-history"` по `Role::Log` / `ElementId`.
  - В результате `jump-to-latest`, угловые кнопки (`@`, ❤️, 📊) и декоративная `floating_date_pill` оказываются **соседями снаружи `Role::List` и `history_focus`** (визуально — на тех же местах):
    - `Tab`: Шапка → Список сообщений (`history_focus`) → [контролы текущего сообщения] → видимые `jump-to-latest` / `@` / ❤️ / 📊 → Композер;
    - `Shift+Tab` от композера: Композер → видимые `@` / ❤️ / 📊 / `jump-to-latest` → `history_focus` (ровно на само сообщение);
    - в AccessKit внутри `Role::List` **только `Role::ListItem`** (сообщения, даты, плашка непрочитанных), без вложенного `Role::Log` и посторонних кнопок;
    - фокус на `jump-to-latest` / `@` не триггерит `history_focus.contains_focused(...)` и `history_key_down`.
  - Учитывать лимит CI **1000 строк** в [`history_message_list.rs`](src/ui/conversation/history_message_list.rs) (на `main` уже 992–993 строки!) — всю новую a11y-обвязку выносить в [`src/ui/history_a11y.rs`](src/ui/history_a11y.rs) (`wrap_history_row_a11y`, готовый шов для `Role::Document` на Этапе 3).
- [ ] **Семантика строк, дат и плашки «Непрочитанные сообщения» + производительность**:
  - Разделить **логический фокус элемента** (`row_focused` / `bar_focused` / `day_focused` — вычисляется всегда, без гейта `a11y_active`, т.к. нужен и для фокус-кольца, и для `.skip_tab_stops`) и **генерацию a11y-текста** (`history_row_a11y_name(row)` — единая точка, вызываемая **только при `self.a11y_tree_wanted(window)`**, чтобы не аллоцировать на 20–30 строках без скринридера и легко подменить на `MessageDoc` на Этапе 2).
  - Сделать **строгий `Role::List → Role::ListItem`** единообразно для сообщений, разделителей дат (`day_separator`) и плашки «Непрочитанные сообщения» (`unread-divider`), с 1-based `aria_position_in_set` (`1..=size`, т.к. `0` в GPUI отбрасывается) и `aria_size_of_set(total)` по всем `a11y_items`:
    - позиции `posinset`/`setsize` предвычислять **один раз на кадр** (перед `MessageScroller`), чтобы внутри `render_history_row` брать их за `O(1)` без пересборки `a11y_items` на каждую строку;
    - `.aria_active_descendant()` ставить только на текущий активный `Role::ListItem` при прямом фокусе на `history_focus`, соблюдая кадровый гард `claim_history_active_descendant: Cell<bool>` (по паттерну `claim_search_active_descendant` из `#1771`; сбрасывать в начале `history_message_list` каждый кадр).
  - В режиме multi-select выставлять `aria_selected` на строках сообщений (вне multi-select не ставить; для альбомов — определить правило частичного выделения).
  - Включить **разделители дат** (`day_separator`) в [`a11y_items`](src/ui/history_a11y.rs) (`A11yItem::Day(ix)` перед `A11yItem::Bar(ix)` и `A11yItem::Row(ix)`):
    - сохранить `day_number` (`civil.day_number()` из [`row_build.rs`](src/ui/conversation/row_build.rs)) рядом с `day_label` в `HistoryRowInputs` / `HistoryRow::Album` ([`history_row.rs`](src/ui/history_row.rs)) и привязать к нему и ключ `A11yFocus::Day(day_number)`, и **`ElementId` `("history-a11y-day", day_number as u64)`** — тогда ни фокус, ни AccessKit `NodeId` не меняются при подгрузке старых сообщений того же дня или удалении первого сообщения дня (и нет риска `Duplicate a11y node id` от `day-{label}`);
    - убрать `.role(...)` и `.id("day-{label}")` из общего хелпера `pill_label` в [`conversation/mod.rs`](src/ui/conversation/mod.rs) (его вызывает также [`tuner_preview.rs`](src/ui/glass/tuner_preview.rs) вне списка; `day_separator` вызывается ещё и из [`pinned_messages/view.rs`](src/ui/pinned_messages/view.rs) — сохранить совместимость) — `Role::ListItem` и `("history-a11y-day", day_number as u64)` вешать строго на инлайновый `day_separator` внутри истории, а на `floating_date_pill` — только декоративный ID `"floating-date-pill"` без роли, сохранив `style_look::service_pill` / `service_fill` и `debug_selector("floating-date")` / `debug_selector("unread-bar")` (проверяются существующими тестами);
    - не применять `.opacity(0.)` к инлайновому `day_separator`, когда `day_focused == true`;
    - по `Enter`/`Space` (и AccessKit `Action::Click`) на сфокусированной дате открывать календарь «Перейти к дате» (`open_jump_date_ui`).
- [ ] **Визуальное фокус-кольцо (только для клавиатуры, без сдвига layout)**:
  - Добавить хелпер `history_focus_visible(window)` (`history_focus.is_focused(window) && window.last_input_was_keyboard()`, по аналогии с `chat_list_focus_visible`).
  - Рисовать фокус-кольцо вокруг сфокусированного `ListItem` (сообщения, разделителя даты или плашки «Непрочитанные сообщения») через существующий [`pressable::focus_ring(cx.theme())`](src/ui/pressable.rs) (inset 2px `BoxShadow`: нулевой сдвиг layout и не обрезается `overflow_hidden` внутри `MessageScroller`; добавить `.rounded_md()` на строке/плашке и `.rounded_full()` на пилюле даты, чтобы тень шла по скруглению; **не** использовать `ThemeStyled::focus_ring_style`), скрывая его при кликах мышью и при переходе по `Tab` на внутренний контрол (где срабатывает его `.focus_visible(...)`).
- [ ] **Жизненный цикл фокуса, клавиатура и вторичные окна**:
  - Убрать жёсткую блокировку входа фокуса и `↑/↓` только за `screen_reader_on(window)` — перейти на `window.last_input_was_keyboard() || self.screen_reader_on(window)`. Сохранить имя `HistoryFocus::ArmedForFirst` (упомянуто в `scripts/view-state-not-chat.txt` для `check-screen-state.py`) и поле `HistoryA11y::force_screen_reader` (используется в 3 других тестовых файлах).
  - Соблюдать правило из ревью `#1771`: **`render` никогда не мутирует `focus`/selection** (только читает состояние; вся актуализация курсора — в событиях/подписках).
  - Заменить лишний `remeasure_items` + `cx.notify()` при смене `A11yFocus` на `self.notify_conversation(cx)` (`gpui::List` и так перерисовывает видимые строки).
  - Вызывать `history_a11y::install` прямо внутри `MessageUi::new(window, cx)` (единая точка для [`on_screen.rs`](src/ui/on_screen.rs) — соблюдает CI-лимит `max:3` в `scripts/hotspots.txt` — и [`chat_window/slot.rs`](src/ui/chat_window/slot.rs)) и хранить подписки в `HistoryA11y` вместо `.detach()`, оборачивая все колбэки в `in_screen_scope` + `in_window_scope(scope, ...)` (захватывая `window_scope_of(window)` + `defer_screen_in` + `notify_conversation(cx)` без дублирования лишних кадров при одновременном `on_focus_in`+`on_focus` / `on_focus_out`+`on_blur`).
  - Завести единый хелпер `current_history_rows(&self)` + `current_scroll_key(&self)` (сверяет `self.history.rows_key` / `anchor.key()` с текущим открытым чатом) и использовать его **во всех** обработчиках `history_a11y` (`focus_in`, `history_a11y_key`, `history_a11y_play_pause`, `ShowContextMenu`), чтобы в пустых/loading состояниях никогда не читались строки предыдущего чата и корректно взводился `ArmedForFirst`.
  - В `history_a11y_focus_in`: скроллить сохранённый `kept` обратно в viewport, если он уехал за экран колесом мыши.
  - В [`history_key_down`](src/ui/shortcut_pack.rs) добавить guard `if !self.message_ui.history_focus.is_focused(window) { return; }`, чтобы `Space`/`Enter`/набор текста на внутренних кнопках сообщения не всплывали в обработчик списка (сохранить гарды контекстов `FOLDER_*`, `STORY_TRAY`, `SEARCH_TABS` и `cancel_unread_seek()`).
  - Клавиатура после клика мышью и с внутренних контролов (консистентно со списком чатов):
    - при клике мышью по пустому пространству между строками / до первого выбора строки (`current == None`): `PageUp`/`PageDown` скроллят как обычно, а `↑`/`↓` стартуют от видимой строки из `scroll_view_probe` (а не прыгают в конец загруженного списка);
    - при клике ЛКМ по строке (без показа фокус-кольца): `chat_ui.focus` тихо якорится на эту строку, поэтому последующий `Tab` идёт по её контролам, а `↑`/`↓`/`PageUp`/`PageDown` сразу переводят в клавиатурный режим от неё;
    - если `↑`/`↓`/`PgUp`/`PgDn`/`Home`/`End` нажаты, пока фокус на внутреннем контроле сообщения (`contains_focused` && `!is_focused`), переводить `A11yFocus` на соседний элемент и возвращать фокус на `history_focus`; **`End`** всегда прокручивает до реального конца истории (`scroll_to_end` / `jump_to_latest_messages` при `has_newer == true`, сохраняя поведение из [`editor_navigation_keys_tests.rs`](src/ui/editor_navigation_keys_tests.rs)); `Escape` остаётся стандартным `CancelSearch` (закрывает верхний слой или чат).
  - В [`ChatUi`](src/ui/chat_ui_state.rs) объединить `focus: A11yFocus` и `last_a11y_index: Option<usize>` в одну маленькую структуру `HistoryA11yCursor` для надёжной реконсиляции (fallback на соседа при удалении/пересборке) и совместного сброса.
  - Добавить `history_focus` в `KeyboardHome` (цепочку возврата фокуса) **и в [`src/ui/app_render/mod.rs`](src/ui/app_render/mod.rs), и в [`src/ui/chat_window/view.rs`](src/ui/chat_window/view.rs)**. **Ловушка `swap_slot`**: [`KeyboardHome::watch`](src/ui/keyboard_home.rs) принимает `places: fn(&T, &App) -> Vec<FocusHandle>` (неизменяемый `&App`), а во время активного скоупа окна [`swap_slot`](src/ui/chat_window/slot.rs) меняет `composer` и `message_ui` местами с `QuillApp`, так что простой `self.slot.try_borrow()` может вернуть хэндлы главного окна. Правильное решение: сохранить `composer_focus` и `history_focus` прямо в [`ChatWindowView`](src/ui/chat_window/view.rs) рядом с `images` при `ChatWindowView::new` (оба создаются один раз в `WindowSlot::new`), либо читать через неизменяемый `owner.read(cx)` с проверкой `windows.scope == Some(this.chat_id)` (паттерн из [`chat_window/mod.rs`](src/ui/chat_window/mod.rs)).
- [ ] **AccessKit-действия, контекстное меню (+ AI-пересказ) и пустые состояния**:
  - На всех `ListItem` (сообщения, даты, плашка непрочитанных) повесить AccessKit-действия `Action::Focus` и `Action::ScrollIntoView` с выделенным allowlist `HISTORY_OPEN_LAYERS` / `history_overlay_blocked` в [`src/ui/esc_stack.rs`](src/ui/esc_stack.rs) (учитывая `WINDOW_LAYERS` для вторичных окон и тест `every_window_layer_is_a_layer`, **не** переиспользуя `sidebar_overlay_blocked`), плюс `!self.context_menu_open()`, `!self.account.passcode.is_locked()`, `in_screen_scope` и `in_window_scope` (а на дате — ещё и `Action::Click` → календарь).
  - На `viewport` списка подключить `ShowContextMenu` (`Shift+F10` / Menu) для открытия контекстного меню сфокусированного сообщения: якорь читать из `hit_rows.try_borrow()` (никогда `.borrow()`), клампить к `viewport.readable` с учётом RTL (`LayoutDirection::global(cx).is_rtl()`, fallback на центр `viewport.readable`), а на дате и плашке непрочитанных делать чистый no-op без всплытия (`MenuFocus::settle` уже возвращает фокус по `Escape`).
  - Добавить пункт **«Пересказать пост» / «Показать оригинал»** (`press_message_summary`) в контекстное меню сообщения — **только при `offers_summary(message, session)`** (ровно то же условие, что и у hover-кнопки `summary_button`): завести свободный слот `order::SUMMARIZE = 52` в [`src/message_menu.rs`](src/message_menu.rs) (`46..=51` заняты, `52` встаёт перед `FORWARD = 55`), собирать всю строку меню целиком хелпером в [`src/ui/summary_ui.rs`](src/ui/summary_ui.rs) через существующие `menu_row` / `info_row` (`info_row` для `MessageSummary::Asking`), чтобы [`message_menu_overlay.rs`](src/ui/message_actions/message_menu_overlay.rs) (968/1000 строк) вырос всего на 2–3 строки.
  - Сделать один общий хелпер `history_placeholder_list(...)` (`history_focus` + `Role::List` + `aria_description`, без дублирующего `Role::Status` — по паттерну `EmptyState` из `#1670`, но не переписывая сами кастомные виджеты на компонент `EmptyState`) для всех пустых/ошибочных/loading состояний в [`src/ui/conversation/conversation_part1.rs`](src/ui/conversation/conversation_part1.rs) (`empty-chat`, `history-load-failed`, `history_skeleton`, `secret_empty_explainer`, `bot_about_intro`, `topic_load_failed_row`, `topic_loading`, `topic_empty`, `locked_intro`, `greeting_intro`), **держа кнопку «Retry» соседом пустого `Role::List`** (сохранив текущую визуальную центровку текста и кнопки), а не прямым ребёнком `Role::List`.
- [ ] **Тесты (инвариантные, по `.claude/skills/prune-tests`) и проверки CI**:
  - **Быстрые unit-тесты в `src/ui/history_a11y.rs`**: `a11y_items` с датами и плашкой, 1-based таблица позиций, реконсиляция `A11yFocus::Day(day_number)` при prepend старых сообщений того же дня и fallback на соседа при удалении.
  - **Поведенческие UI-тесты в [`src/ui/history_a11y_tests.rs`](src/ui/history_a11y_tests.rs)** (проверяем через `window.focused()` и `a11y_tree_snapshot()` с `set_a11y_forced(true)` **без** костыля `force_screen_reader`, **не** хардкодим точный текст `aria_label` и точное число `Tab` внутри строки — чтобы не переписывать на Этапах 2–3; учитываем 2-кадровый цикл при первом входе в новый чат; **никогда** не использовать `#[cfg(all(test, ...))]` из-за `ci.yml`):
    - обновить `without_a_screen_reader_arrows_keep_their_ordinary_meaning`: клик по пустому фону оставляет `history_focus_visible == false` и `current == None` (`PageUp`/`PageDown` скроллят как раньше, `↑`/`↓` стартуют от видимой строки);
    - **покрытие `.skip_tab_stops` в `src/ui/`**: вложенность, `TabStopMap::replay` на кэшированном `AppSlice::Conversation`, `Tab` с кликнутого контрола внутри подавленного поддерева;
    - Tab-порядок `Header → History → [контрол активной строки] → jump-to-latest/Composer → InfoPanel` и обратный `Shift+Tab` **в обоих режимах — Floating (включая тест с открытой `InfoPanel` и отсутствие фантомных таб-стопов от `tab_group`) и Classic** (пропуск контролов соседних строк, `CornerActions` вне `Tab`);
    - клик ЛКМ по неактивной строке / её контролу (фокус-кольцо не появляется, последующий `Tab` идёт по контролам этой строки, а `↑`/`↓` стартуют от неё; ПКМ фокус не меняет);
    - `↑`/`↓` по сообщениям, датам и плашке непрочитанных, возврат фокуса с внутренней кнопки, `End` (включая прогон [`editor_navigation_keys_tests.rs`](src/ui/editor_navigation_keys_tests.rs)), `Enter`/`Space` на дате → календарь, `history_key_down` не ломает `Space` на внутренней кнопке;
    - `a11y_tree_snapshot()`: строгий `Role::List → Role::ListItem` (с 1-based `posinset`/`setsize`, непустые `name`), `jump-to-latest`/`corner_buttons`/`floating-date-pill` снаружи `Role::List`, `focus_out` сбрасывает `ActiveDescendant`;
    - `Shift+F10` меню сообщения (включая no-op на дате/плашке) + пункт «Пересказать пост» только при `offers_summary`;
    - AccessKit `Action::Focus`/`ScrollIntoView` (+ блокировка через `history_overlay_blocked`, под lock screen и открытым меню);
    - пустой/loading чат (`ArmedForFirst`, без чтения stale rows предыдущего чата) и вторичное окно чата (`ChatWindowView`).
  - Прогнать все CI-скрипты из `AGENTS.md` и `ci.yml` (`check-implicit-state.py`, `check-stage-enums.py`, `check-request-match.py`, `check-owned-timers.py`, `check-refcell-borrows.py`, `check-screen-state.py`, `check-window-scope.py`, `check-layout-style.py`, `check-lang.py`, `check-file-size.sh`, `check-hotspots.sh`, плюс отсутствие `cfg(all(test`).

### Этап 2. Единая семантическая модель сообщения (`MessageDoc`) и обновление `message_a11y.rs`
Цель: полноценное, локализованное озвучивание всех типов сообщений и их разметки при `↑/↓` из единой модели.

- [ ] Спроектировать чистую структуру `MessageDoc` (в библиотечном крейте `src/`, без UI-зависимостей, легко покрываемую unit-тестами):
  - метаданные (прочитано/не прочитано, отправитель, `via @bot`, ответ с цитатой, переслано от, закреплено, статус выделения);
  - семантические блоки тела: `Heading { level, runs }`, `Paragraph { runs }`, `Blockquote { collapsible, expanded, runs }`, `CodeBlock { language, text }`, `List { ordered, items }`, `Table { rows }`, `Media { ... }`, `Album { items }`, `Poll { ... }`, `Checklist { ... }`, `LinkPreview { ... }`, `FactCheck { ... }`, `InlineKeyboard { ... }`, `Comments { count }`, `Reactions { ... }`;
  - инлайн-элементы (`InlineRun`): обычный текст, `Link { label, target }`, `Code`, `Spoiler { revealed, text }`, `Mention`, `Hashtag`, `BotCommand`, `Timestamp`.
- [ ] Закрыть текущие пробелы в [`src/message_a11y.rs`](src/message_a11y.rs):
  - `MessageContent::RichMessage` (все варианты `RichBlock`, а не `preview()`);
  - `FormattedText` и подписи с учётом `entities` (нераскрытый спойлер не зачитывает скрытый текст; цитаты, блоки кода с языком, ссылки);
  - альбомы (`HistoryRow::Album` — тип и количество элементов + подпись);
  - чек-листы (пункты и состояние выполнено/нет), опросы (варианты и выбор), кнопки бота, число комментариев, платные медиа;
  - локализованный аудио-формат времени с учётом `ClockStyle` из `src/local_time.rs` (как в `chat_row_a11y.rs`).
- [ ] Реализовать рендер `MessageDoc → aria_label` с локализованными строками в `lang/en/...` и unit-тестами.

### Этап 3. Дочернее AccessKit-поддерево (`Role::Document`), инлайн-ссылки/спойлеры (`Tab`) и навигация по альбомам (`←`/`→`)
Цель: сфокусированное сообщение экспортирует живую веб-подобную структуру в AccessKit с рабочими кликами (при `a11y_active`), а клавиатурная навигация по инлайн-ссылкам/спойлерам (`Tab`) и плиткам альбома (`←`/`→`) работает **как со скринридером, так и без него**.

- [ ] Доработать `A11ySubtreeBuilder` в [`third_party/gpui/src/window/a11y.rs`](third_party/gpui/src/window/a11y.rs):
  - поддержка вложенных синтетических контейнеров (`push_group` / `pop` или замыкание `with_child_group`),
  - регистрация `Action::Click` для синтетических узлов (чтобы клик по синтетической `Role::Link` вызывал `InlineAction`),
  - при необходимости — проброс `url` в `accesskit::Node` для ссылок.
- [ ] Эмитить поддерево `Role::Document` из `MessageDoc` только для сфокусированного сообщения при `a11y_active`:
  - для `RichBlock` — повесить семантические роли (`Heading` + `aria_level`, `List`/`ListItem`, `Table`/`Row`/`Cell`, `Details`/`Button`) прямо на соответствующие блоки в [`src/ui/message_text/rich_block_element.rs`](src/ui/message_text/rich_block_element.rs) или собрать их централизованно из `MessageDoc`;
  - для инлайн-сущностей (`Link`, `Code`, `Spoiler`, `Blockquote`, `PreCode`) — генерировать синтетические узлы со стабильными `NodeId` и `Action::Click` → существующие обработчики `InlineAction` / раскрытия спойлера / копирования кода;
  - в [`src/ui/history/album_tile.rs`](src/ui/history/album_tile.rs) выставлять `.role(Role::Button)` и локализованный label («Фото N из M» / «Видео N из M» / «Спойлер») также для плиток под спойлером (`covered == true`).
- [ ] Расширить клавиатурную навигацию внутри текущего сообщения (**работает и с выключенным скринридером**, вычисляется только для одного сфокусированного сообщения):
  - **инлайн-ссылки, спойлеры и копируемый код в тексте**: включить в порядок `Tab` / `Shift+Tab` текущего сообщения (наравне с существующими контролами сообщения, уже работающими с Этапа 1), с визуальной подсветкой/рамкой вокруг активного текстового диапазона и активацией по `Enter` / `Space`;
  - **`←` / `→` на альбомах (`HistoryRow::Album`)**: шаг **только по плиткам альбома** (фото/видео/файлы) с переносом фокуса и визуального фокус-кольца на выбранную плитку и остановкой на границах альбома; на не-альбомных сообщениях ничего не делают;
  - **`↑` / `↓`**: в любой момент возвращают фокус на `history_focus` и переходят на соседнее сообщение;
  - **`Enter` / `Space` / `Shift+F10`**: активация / контекстное меню текущего активного элемента (самого сообщения, конкретной плитки альбома, инлайн-ссылки, спойлера или кнопки).
- [ ] Проверить в headless AccessKit-тестах, что:
  - дерево не раздувается на несфокусированных сообщениях;
  - при `a11y_active == false` поддерево `Role::Document` не строится, но клавиатурная навигация по инлайн-ссылкам/спойлерам (`Tab`) и плиткам альбома (`←`/`→`) продолжает работать;
  - `Tab`/`Shift+Tab` проходят все интерактивные элементы текущего сообщения (включая инлайн-ссылки) и выходят наружу, а `←`/`→` листают только плитки альбома;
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
- [ ] Порядок чтения AccessKit-дерева в Floating-режиме ([`src/ui/app_slice/floating_column.rs`](src/ui/app_slice/floating_column.rs): порядок `Tab` чинится уже на Этапе 1 через `tab_group`/`tab_index`, при необходимости позже выровнять порядок узлов дерева).
- [ ] Плавающие угловые кнопки истории ([`src/ui/jump_buttons.rs`](src/ui/jump_buttons.rs): клавиатурный доступ к контекстному меню «Отметить всё как прочитанное» на `@`, ❤️, опросах).
- [ ] Шапка чата (`conversation-identity` с именем и статусом вместо статичного label), `selection-bar`, `pinned-message-bar`, `player_bar`, `chat_top_bars`, `chat_search_bar`.
- [ ] Композер (`composer-field` с контекстом ответа/редактирования, `composer-note` с `Role::Label`, клавиатурный доступ к меню отправки и записи, единая семантика `ListBox` для всех выпадашек автодополнения) и футеры каналов/ботов.
- [ ] Спецрежимы: треды (`thread-history`), форумы и вкладки тем (`subsection_tabs`), просмотр закреплённых (`pinned_messages/view.rs`), Saved Messages sublists и отдельное окно чата (`chat_window/body.rs`).

---

## 5. Принятые и открытые решения

Принято для Этапа 1 и Этапа 3:
- **Строгий `Role::List → Role::ListItem`** + 1-based `aria_position_in_set` / `aria_size_of_set` («X из Y» по загруженному окну) — единообразно для сообщений, **разделителей дат** (`day_separator`, ключ и ID по `civil.day_number()`, `Enter`/`Space`/`Click` → календарь) и плашки **«Непрочитанные сообщения»** (`unread-divider`), все входят в `↑`/`↓` уже на Этапе 1 (одним PR).
- **Порядок `Tab` в Floating-режиме** — чиним сразу на Этапе 1 через **stateless `div()` без `.id(...)`** (чтобы не автосоздавать скрытые `FocusHandle` и не ломать layout): внутри `column` в [`floating_column.rs`](src/ui/app_slice/floating_column.rs) ставим stateless `div().tab_group().tab_index(0).relative().size_full()` (внутри `Header = 0` внутри `top`, `History = 1` на stateless-обёртке `rows`, `Composer = 2` на stateless `pill_box()`), а внутри `side-panels` в [`shell_layout/view.rs`](src/ui/shell_layout/view.rs) — stateless `div().flex().flex_1().min_w_0().size_full()` с `.tab_group().tab_index(1)` только в Floating-режиме, чтобы `InfoPanel` оставался после чата (без изменения z-order и без влияния на Classic).
- **Границы `Role::List` и `history_focus`** — вешаем на `viewport` внутри `MessageScroller` через единый `with_viewport(...)`; видимые `jump-to-latest`, `@`, ❤️, 📊 (и кнопка `Retry` при ошибке загрузки) остаются соседями снаружи `Role::List`.
- **Изоляция `Tab`-стопов и клик мышью** — через `skip_depth` + `TabStopOperation::{SkipStart, SkipEnd}` в `TabStopMap` завендоренного `third_party/gpui` (сохраняя `insert` для `by_id` и `replay`, без мутации `FocusHandle`; CI-покрытие — поведенческими тестами в `src/ui/`); строго ЛКМ (`MouseButton::Left`) по строке тихо якорит `chat_ui.focus` без фокус-кольца (консистентно со списком чатов; ПКМ фокус не меняет), а клик по пустому фону оставляет `current == None`.
- **Hover-кнопки `CornerActions`** — всегда `.skip_tab_stops(true)` (не засоряют `Tab` и не зависят от положения мыши), а пункт **«Пересказать пост» / «Показать оригинал»** сразу добавляем в контекстное меню сообщения (`order::SUMMARIZE = 52`, сборка строки в [`summary_ui.rs`](src/ui/summary_ui.rs) через `menu_row` / `info_row`) строго при `offers_summary(message, session)`.
- **`Escape`** — сохраняет стандартное поведение `CancelSearch` (закрыть верхний слой, иначе закрыть чат), даже с внутренней кнопки сообщения.
- **Визуальное фокус-кольцо (только при клавиатурном вводе, без сдвига layout)** — **включаем** через существующий [`pressable::focus_ring(cx.theme())`](src/ui/pressable.rs) (inset 2px `BoxShadow`, не обрезается `overflow_hidden`, `.rounded_md()` на строке/плашке и `.rounded_full()` на дате): на Этапе 1 оно рисуется вокруг сфокусированного `ListItem` (сообщения, даты или плашки непрочитанных) и автоматически передаётся внутренним контролам при `Tab` (их нативные `.focus_visible(...)`), на Этапе 3 добавляется подсветка инлайн-ссылок/спойлеров и перенос на плитки альбома при `←`/`→` (работает и с выключенным скринридером).

Открытый вопрос перед Этапом 2:
1. **Подробность разметки в `aria_label` при `↑/↓`**: объявлять каждую ссылку/форматирование inline в тексте (может быть шумно на текстах с 10 ссылками) или объявлять структурные блоки (заголовки, цитаты, код, списки, спойлеры) + краткий итог по интерактивам (например, «2 ссылки»), оставляя детальную навигацию для `Tab` / режима обзора?
