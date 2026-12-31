# The look of the Notedown app

This is the look of the new Mac app. It is written in Rust with egui and lives in
`app/src-tauri/gui`. The app you can download today still has the old look.

Paper and ink, as in the Notedown icon. A warm paper ground, dark ink for text, and ink for what is
selected, as on an e-ink screen. Colour is only for states. The app is quiet: it shows what I need
and nothing blinks.

The code has these values in two places: colours in `src/theme.rs`, sizes in `src/metrics.rs`. A test
compares the table below with the code. Another test finds colours, fonts and sizes that are written
anywhere else.

## Colours

Light and dark follow the system.

| Name | Light | Dark | Use |
|---|---|---|---|
| `background` | #F6F4ED | #1D1C1A | The ground of a window |
| `side` | #E9E6DC | #151412 | The ground of a sidebar |
| `sheet` | #FFFEFA | #E9E6DC | The paper of a page |
| `ink` | #1D1C1A | #E9E6DC | Text, icons, the main button, what is selected |
| `muted` | #625D53 | #A39E92 | Second text: dates, folders, explanations |
| `rule` | #DDD9CC | #34322E | The line between two parts |
| `tint` | #D7D3C5 | #35332E | The row under the pointer, the place in the sidebar |
| `edge` | #8C877A | #7D786C | The edge of a button or a field |
| `field` | #FFFEFA | #272622 | The ground of a field and of a plain button |
| `ok` | #2F7D4F | #5CB27E | Fine |
| `wait` | #9A6412 | #D9A441 | Something waits |
| `bad` | #B3261E | #E5675F | Something is wrong |

### What stands on what

Text has a contrast of at least 4.5 to 1. Marks and edges have at least 3 to 1. The tests measure
these pairs in light and dark.

- On `background` and `field`: `ink`, `muted` and the three state colours, also as text. The edge of a
  control.
- On `side`: `ink` and `muted` as text. A state only as a mark with a word in `muted` beside it. The
  edge of a control is `muted`, because `edge` is too weak there.
- On `tint`: `ink` as text. Second text is `ink` at 82 percent, because `muted` is too weak there. A
  state only as a mark. The edge of a control is `muted`.
- On `ink` (a selected row, the main button): `background` as text, second text at 82 percent. No
  state colours.
- On `sheet`: only the page itself.

### Rules

- A state is never told by colour alone. There is always a word, and the word says what is going on.
- Green is fine, amber waits, red is a problem. No other use of these colours.
- One main button at most. It is filled with ink.
- Icons have the colour of the text beside them.

## Text

IBM Plex Sans for everything, IBM Plex Mono for code, commands and paths to copy. Sizes are in points.

| Style | Font | Size | Use |
|---|---|---|---|
| `body` | Regular | 13.5 | Names and text |
| `body_medium` | Medium | 13.5 | A selected row, a name above a second line |
| `body_strong` | SemiBold | 13.5 | The name on a card, the end of a path |
| `secondary` | Regular | 13 | Dates, sizes, explanations, the lines of a card |
| `button` | Medium | 13 | Buttons |
| `small` | Regular | 12 | Times and states |
| `small_medium` | Medium | 12 | The name of a group, the heads of a table |
| `title` | SemiBold | 15 | The name of a list, the state in the small window |
| `display` | SemiBold | 20 | The name of a settings page, the biggest heading of a note |
| `reading` | Regular | 14 | The text of a note |
| `reading_strong` | SemiBold | 14 | Strong words, a small heading and the head of a table in a note |
| `raised` | Regular | 10 | A letter above or below its line in a note |
| `heading` | SemiBold | 16 | A heading in a note |
| `mono` | Mono | 13 | Code and commands |
| `mono_large` | Mono | 20 | An address to type off the screen |

Letters that IBM Plex does not have, like Japanese or Hebrew, come from the fonts of the Mac. They are
loaded when a text needs them. Emoji come from there too. You only see a box
when no font on the Mac has the letter.

Words from right to left, like Hebrew and Arabic, stand in the order in which they are read. VoiceOver
gets the text as it was written. The lines stay at the left edge, so that a list keeps its line.

## Space

- The steps are 2, 4, 6, 8, 12, 16, 20 and 24 points.
- A row of the sidebar is 30 points high, a row of a table 34, a control 28.
- Corners are 6 points round on controls and rows, 12 on windows and 3 on pages.
- Lines are 1 point. The mark around what has the keyboard focus is 2 points of ink.
- Shadows only below menus. Windows get theirs from macOS.

## Icons

[Lucide](https://lucide.dev), in one colour. They are 16 points in rows and 12 points for the small
arrows. A folder looks closed, in the lists and in the tree. Only a folder that is open in the tree looks
open, and not when it is known to have no folders in it. An icon without a word beside it is a control
with a name for VoiceOver and a tooltip. The menu bar and file dialogs come from macOS.

## Controls

Every window uses the controls in `app/src-tauri/gui/src/widgets`.

| State | Look |
|---|---|
| At rest | A plain control has the ground `field` and an edge. The main button is filled with `ink` |
| Pointer on it | The ground is `tint`, what is filled with `ink` is a little weaker. A field keeps its ground and gets an edge in `ink`. The chosen place in the sidebar is a little stronger than `tint` |
| Pressed | One more step of the same |
| Keyboard focus | A ring of ink, 2 points away from the control. The control itself stays as it is |
| Off | No ground, an edge in `rule`, text in `muted` |
| Busy | The ground is `tint` without an edge, and the text says what is going on. It keeps the focus |

- A button after which something is gone has an edge in `bad` and its text in `ink`. Under the pointer
  it is filled with `bad`. It is never the first one to have the focus.
- A quiet button stands beside a title or at the foot of a column. It has only its words or its icon in
  `muted`, and gets the ground `tint` under the pointer.
- Tab goes to every control, Space and Return press it. In a list and in a choice the arrows move.
  Escape closes what is on top, one thing at a time. The focus goes back to where it was.
- A page or a sheet scrolls to what gets the focus from the keyboard, with its ring. A click never
  makes it jump.
- A page has one scroll area. What scrolls inside of it is a box that draws the ring around itself,
  like the box for notes, because only the inner one of two scroll areas moves.
- Return and Space press once, however long they are held, and not together with Cmd, Ctrl or Option.
  A held Escape closes one thing.
- What comes or goes around a control takes neither its focus nor its open list.
- A page asks one question at a time.
- A field in a form has its name above it. A field in a row of the settings or a search does without.
- Return in a field of a form presses its main button, and does nothing while that is busy.
- When a setting has a value that this version does not know, nothing is shown as chosen.
- A question has one safe answer. It has the focus first, and Escape gives it.
- What is selected in a list is filled with `ink`. Selected text is on `tint`, one step stronger.
- A control is at least 24 points high and wide. A text that does not fit ends in "..." and the
  tooltip has all of it. In a narrow window the control of a setting goes below its text.
- Each state has a shape of its own: a full dot is fine, a ring that is half full waits, a triangle
  is a problem, an empty ring is off.
- A progress shows its share and does not move between two shares. Without a known share it is three
  still dots.

## The small window

- It is 340 points wide and as high as its content. The width stays, whatever it says.
- On top stands what needs you, then what goes on, then small and quiet what is only good to know.
  When all is well it says so in one line.
- It has one main button: the one that helps, or Open Library when nothing is wrong. That button has
  the focus when the window opens.
- A line shows at most four rows of an error. The tooltip has all of it.
- It opens at the top, with the whole entry of the main button in view. After the first key or click it
  stays where you put it.
- What has the focus never goes away without the main button taking it over.
- VoiceOver reads out the title on top and the last failure when they change, never a time.
- When the screen is too low the new notes scroll and what needs you stays. The foot always stays. The
  last note in view is cut at its middle then, so you see that more follows.
- The title of a problem is a sentence that says what is wrong. The reason stands below it.
- A note has its title and time, below them the folder and the first words in `muted`, with a middle
  dot between the lines. The folder Note is left out. The tooltip has the whole path.

## The library

- It has the sidebar, the list and the open note. Without a note the list is a table over the whole
  width, beside a note it is a list of cards. Both have the same order, the same picked row and the same
  place.
- Beside a note the sidebar folds below 1100 points and the list below 900. The button beside the
  buttons of macOS brings them back. Without the sidebar the title of the list stands right of that
  button, in one line with the path. Its buttons go into a line below when they have no room beside it.
- The lines between the columns can be dragged, and moved with the arrows. The sidebar is 180 to 340
  points wide, the list 260 to 440. An open note keeps at least 320.
- The list and the tree have the focus as a whole, and the arrows move inside of them. The ring is
  around the picked row. It shows only after a key, not after a click.
- What is picked is in view as a whole, with its ring, until you scroll. Nothing fades at the edge of a
  list, of a menu or of the small window: it would lie over the row in focus.
- A new note has a dot of 6 points before its name, in a table and on a card.
- A card has the name and the time, up to two lines of the note and the folder directly below them. All
  cards have one height, and what is free is at the foot. A folder or a file between
  cards is one line with its icon.
- A path is cut on the left, because its end says where you are. When not even the folder beside the
  name has room, the name of that folder is cut.
- An empty place says why in one quiet sentence in its middle, a little above the centre. When
  something helps, its button stands below.
- What went wrong with a folder stands above its rows with Try Again. What went wrong with something you
  did stands in a line at the foot until you say OK.
- The foot of the sidebar says the same as the first line of the small window. A click on it opens that
  window.
- VoiceOver reads a row as one sentence: its name, what it is, and its columns. By itself it reads only
  what went wrong.

### Search

- As soon as the field holds a word the results stand in the place of the list, as a table or as cards.
  An open note stays open beside them. Escape brings the list back with its picked row and its place.
- The switch stands in a bar of 44 points above the results, and only then: "This list" in New and All
  notes or "This folder" in a folder and in the bin, and "Everywhere". With "Everywhere" the title is
  "Search Results". Else it stays the name of the place.
- The heads and Sort are gone, because the results have their own order: first the names, then the notes
  with the text, each with a small heading in `muted`.
- A found name is one line in the table with its folder on the right. A note that was found by its text
  has two lines: its title, its folder and the page, and below them the line with the words. The room
  between two notes is larger than the room between the lines of one. Beside a note it is a card with the
  page in the place of the time.
- What was found is in ink with a line of 1 point below it, in the names and in the text, so it is not
  known by colour alone. When the first found word of a line would not be in view, the line begins up to
  three words before it with "..." in front. The tooltip and VoiceOver have the whole line.
- "Searching..." stands at the right in the bar of the switch. In a list that is too narrow for that it
  stands in the line of the title. The rows of before stay until the new ones are there. What is not
  found says so below its heading.
- What could not be searched says so below its heading, with Try Again beside it. The other part keeps its
  results.
- Beside a note the list shows also below 900 points while a search is on.

### Files

- New Folder and Add Files... stand in the bar of a folder. Restore and Empty Recycle Bin stand there in
  the bin. What is not possible now is off, and stays in its place.
- A row, a folder of the tree and the empty part of a list have a menu. It opens with a right click, with
  Ctrl and a click, and with Ctrl and Return or Shift and F10. What is not possible is off in it, and the
  arrows leave it out. A menu does what it says with what it was opened for, also when the list is another
  one by then.
- Save as PDF... stands below Save Markdown... in the menu of a note. It works for a note without text too.
  While the note goes into its PDF the entry is off and says so. When it is done nothing is said. What went
  wrong stands in the line at the foot, with the name of the note. When two notes were not saved, the second
  is said after the first was closed.
- The two entries to save say in their tooltip why they are off.
- A menu shows the keys that do the same where it was opened, muted at its right edge. A line stands before
  Delete. Opened with the pointer it marks nothing until the pointer moves onto an entry or an arrow goes to
  one. Opened with the keys it marks the first entry.
- F2 or Rename types a name over the old one, in the same place, with the part before the ending selected.
  In the tree F2 is for the marked folder. The six folders of the device keep their names. A column that has
  no room any more stays until the name in it is typed.
  Return and a click elsewhere take the name, Escape drops it. A new folder gets its field above the first
  row.
- A row that is dragged has its name on a small label beside the pointer. The folder that takes it has a
  ring and is filled, so that it does not look like the focus. It is the same for files from the Finder, and
  they go into the folder that was marked last. A closed folder of the tree opens when you wait on it, and a
  list scrolls at its edges.
- What goes on with files is one line at the foot, with a name, how far it is and its buttons. With more
  than one job it opens to a list. By itself it opens only for a question.
- What went wrong stays with Retry. What is done goes after 6 seconds.
- Questions show one at a time, the oldest first, at the top of the open list, with "Question 1 of 3" when
  more wait. The buttons stand beside the words when there is room, else below them. All of them show
  without scrolling. The closed line only says that something is asked, and Show opens the list.
- A question takes the focus to the answer that loses nothing, but not from somebody who types or drags, or
  who has a menu open. Afterwards the focus goes back. A click beside the answers does not change that. The
  answers of something new count only after 0.4 seconds, also Return and Escape, because they can be for
  what was there before.
- The tick for all files of a drop goes with its box. It is for each file that asks after it, but not for one
  that is tried again after it.
- The question before the bin is emptied stands above its rows. Cancel has the focus, so Return never
  empties it.
- When something cannot come back under its name, its row in the bin has a field for another name and says
  why beside it. Without the bin on the screen its job asks. It never asks in both.
- The buttons of the rows, of the questions and of the jobs end at the right edge of the search field.

- Info in a menu, or its button in the head of the note, opens a small panel there with the name and the
  facts: Created, Changed, Size, Pages, Contents and Folder. The words stand muted on the left, the values
  begin in one line right of them and can be marked and copied. A fact that is not known has no line. One
  that is still looked up has its line with "...", so nothing above it moves. Created is the time that the
  clock of the Supernote showed. Escape, Tab, a click beside it and a second click on the button close it,
  and the focus goes back. The panel keeps its place when a line goes, and below its button it goes along
  with the button. After a rename it shows the new name and the new folder. It ends when the item is
  deleted here, and the one of the button when another note opens.

### The open note

- The pages stand on the left and their text on the right, and both scroll together. A text that is in view
  as a whole gives the wheel to the pages, and Home and End go to the start and the end of both. The divider
  between them stays between 20 and 80 percent, and two clicks on it bring back the half. The scroll bar of
  the pages stands 4 points beside it. Below 1000 points one of
  the two shows, with a switch at the foot. What a search found shows the text.
- The head has the path, the zoom, the menu More, Save Markdown..., Info and the button that closes the
  note. Save as PDF... stands only in More. When the name and its folder have no room beside them, Save
  Markdown... goes there too, above it. When the title would get less than 120 points, the zoom goes there,
  and Info last.
  While the note opens the zoom has its room already, and it keeps it after an error, so no button moves when
  the pages come or at Try Again. An entry of More that is off says why.
- A page is as wide as its side, with its number below it. Until its picture is there its place has the
  right shape and says so. A page that failed says why in its place, with Try Again. When no picture is on
  its way, because the note is not up to date, its place stays empty.
- In the dark look the paper has the darker `sheet`, only on the screen. What is copied, saved or shared
  is the file as the device made it.
- The zoom goes from 100 to 300 percent, with the buttons, with Cmd and +, - and 0, with two fingers or with
  Cmd and the wheel. What is below the pointer stays there. While it moves the old picture is stretched, and
  0.15 seconds after it the page is sharp. 100 percent is the width of the side, so its tooltip and
  its name for VoiceOver are "Fit Width". In the large view it is "Whole Page".
- Two clicks on a page, Return or Space show it alone over the whole window. The arrows go to the other
  pages. Escape closes it, and the note goes to the page that was shown last.
- The menu of a page has Copy Image, Save Image... and Share... It opens only where the picture of the page
  is there.
- What the note waits for, or that it is not up to date, stands in one line below the head. What went wrong
  before there was anything to show stands in the middle, with Try Again.
- The foot says which page it is.
- The text of a page is Markdown and shows as formatted text: headings, lists with the numbers of the note,
  tables, quotes, code, links, bold, italics, strikethrough and letters above or below their line. A checkbox
  only shows its state. `<br>` begins a new line, also in a cell. All other HTML is plain text, a picture
  shows its words and its address, and nothing is ever loaded.
- A line has about 72 letters at most. In a wider side the lines stand in the middle. From line to line it
  is 21 points. There are 24 points above a big heading, 20 above a middle one and 16 above a small one,
  12 between paragraphs and 4 between the items of a list, so a heading belongs to what follows.
- A table has thin lines between its rows and a stronger one below its head. Its cells wrap first. When it
  is still too wide, it scrolls sideways in its own place, and so does a long line of code. A thin bar is
  always there then, below the last row or in the ground of the code. The arrow keys to the left and right
  move the first one in view.
- Code stands on the ground of the sidebar, in a line of text too. Quotes have a line on their left.
- A Mermaid flowchart or sequence diagram shows as a picture at the left edge of the lines, without a ground
  or a frame of its own, and without an empty edge. Its words are 13.5 points. A wide one gets smaller, so
  that all of it is in view, as long as its words keep 9.5 points. When that is not enough, a flowchart is
  laid out for a narrow place, and what is still too wide has words of 11 points and scrolls sideways like a
  table. While the side gets another width the picture is stretched, and 200 ms after that there is a sharp
  one. The words of a message have a small ground, so that no line goes through them. A box has the ground
  of a field, a line of 1 point in `edge` and round corners of 6. A choice, a circle and a note have `tint`,
  a group `side`, and an arrow is 1.25 points in `muted`. The colours and links that the source asks for are
  not used.
- Until its picture is there, the place of a diagram is empty and as high as its source, and what is in view
  does not move when it comes. One that cannot be drawn shows its source as code, with "This diagram cannot
  be drawn." above it. When it only took too long, it is tried again after 30 seconds, when it comes back
  into view.
- A click on a diagram shows it over the whole window, and so do Return and the space bar when it has the
  focus. The pointer is a hand there, and with the pointer or the focus on the diagram a small sign with a
  magnifying glass stands in its upper right corner, on the ground of a field with a line in `edge`. Its
  tooltip is "Show Large". A drag, Shift and a click, and a click that closes a menu do not open it.
- The large view of a diagram is the one of a page, without the buttons to other pages. Its title is
  "Diagram", and the zoom at 100 percent is "Whole Diagram": all of it is in view, but not more than twice as
  large as in the text. It is laid out for the window, in the arrangement with the largest words, so it can
  be another one than in the text. Its zoom has the steps of the pages. When they do not make it twice as
  large as in the text, there are more: 400, 600, 800, 1200 percent and so on. The arrow keys scroll it. When
  the text around the diagram changes, it stays as it is. It closes when the diagram changes or goes.
- The menu of a diagram has "Show Large" and "Copy Source" above the entries of the text.
- A link has a line below it and says its address in the tooltip and to VoiceOver. A click opens it in
  the browser. Only http and https are links, everything else is plain text with its address. So is an
  address over 2,000 bytes, one with a name before its host and one with signs that nobody sees. The tooltip
  cuts a long address behind the host with "...".
- What a search found has the ground of a hovered row and a strong line on its left. The found words have a
  stronger ground and a line below them. In a table it is the row, in a list the item, in code the line. A
  diagram gets a line of 1 point in ink around it, 4 points away, and one of 4 points on its left.
  A click in the text takes the mark away.
- The mouse marks text over paragraphs, lists, tables and pages, two clicks a word, three a paragraph. Shift
  and a click goes on from there, and Cmd+A marks the whole note. A text from the right to the left is marked
  as a whole. So is a diagram, whose copy is its source, but clicks do not mark it. A copy has the words as
  they were written, with tabs between the cells of a table. Code in a list is copied without the indent of
  the list.
- The switch "Markdown" at the foot shows the Markdown as it is, and a copy then gives the Markdown. The
  window keeps the choice.
- A page over 1 MB shows its start and says so.
- A note counts as seen when its text or the picture of a page was on the screen for one second, also in the
  large view.

## The settings

- The window opens with 780 x 500 points and is never smaller than 640 x 480. The sidebar has the pages in
  three groups, and the row of the open page has the stronger ground. Both sides scroll by themselves. A
  page that goes on below the edge has a thin bar at its right edge, also while nobody points at it.
- A page is one column, 640 points wide at most, that starts with its name. Only About stands in the
  middle and starts with the icon of the app.
- One row for each setting: its name, a line that explains it, and the control at the right edge. A thin
  line stands between two rows. A row with a line of explanation is 76 points high at least, one without
  56. The next part of a page has its name in small letters and more room above it than below.
- A change takes effect at once. The switch shows the new value while it is saved. When that fails, it goes
  back and the line below its name says why, with the red mark. What went well has the green mark. Only a
  new place for the server and a login have a button, because they need more than one field.
- A button that works says so ("Saving...") and keeps its place and the focus. The controls that wait for
  it are off.
- What went wrong and belongs to no row, a check for an update for example, stands in a box with the red
  mark.
- What deletes the login asks first, right below its button. "Cancel" has the focus, and Escape is Cancel.
- The field of a password is empty after each try and when another page opens. After a mistake it has the
  focus again.
- A page that waits for the status says "Looking at the status..." and nothing moves in it.
- The address for the Supernote stands in large letters in a box and can be selected. The steps to keep it
  are closed at first, and the line at their button says what is open. In the setup they are open. The
  values for the router stand close together below their step, each with its copy button. An old
  address of the Supernote has a card on top of the page with the mark of waiting, never the red one: the
  network of somebody else can look like the own one, so its text begins with the condition. In a network
  that is surely another one the card has the empty mark and no advice. A sync or a login after the change
  proves the address, and then there is no card.
- A button that opens something outside of Notedown and fails says so in its own row.
- What runs for a long time has its progress and its Stop or Pause where the button was that started it.
  Both are one control, so the focus stays when it starts or stops. When the control with the focus goes
  away, the next step of the page gets the focus, but never a button that deletes.
- Handwriting is ink on paper: dark on light, also in the dark look, because that is how it was written. A
  line fits the width of the page. When its letters would get too small, the paper scrolls sideways, also
  with the arrows.
- The ink of a line, its text and its answers stand close together, so that all of it is on the screen at
  once, also in the smallest window. "Right" is the main button at the right end, "Undo" stands alone at the
  left. While a line waits, what stands above it is short.
- An answer counts only for what was on the screen when the press began. The second click of a double click
  does nothing on a line that has just come.
- The licence of a model stands above its download, and there is no download before the licence is there.
- The setup is one page with seven steps. The title of a step has its state as a word at the right and as a
  mark with a line below it. The step that is next has a larger title, its controls are open, and only it has
  a main button. A step that waits shows only its title, in the quiet colour. A done step is as quiet, and a
  press on its title opens its controls. A step that works or has a mistake is always open.
- The setup opens with the next step at the top of the view. After that the page never moves by itself: when
  a step above gets longer or shorter, what somebody reads stays where it is, and so does the field where
  somebody types. Only "Import again" brings its step to the top.
- No step closes while somebody works in it: with the focus in one of its fields or with something typed that
  is not saved it stays open, also when it is done or has to wait again. It closes when the focus leaves it.
  One that waits closes then also with something typed, which is kept, and its title closes it too. The
  buttons that send its form are off, with the reason in the row.
- A form that was sent and worked closes its step, and the title of the next step comes into view with the
  focus. Only what somebody typed after the press keeps the step open. When it did not work, the focus stays
  where it was. The view and the focus also stay when somebody scrolled after the press and nothing has the
  focus.
- The line of a done step says what is left to do outside of the app, because the step is closed then.
- When the control with the focus is gone, a field or a harmless button of the same step gets it, after a done
  step one of the next. Else the focus goes to the title, never to a button that starts something. VoiceOver
  reads out each new state once, and never the progress of a job.
- A button that is off has its reason in its row, where everybody can read it.
- Several warnings in one box have one line each, with the first thing to do on top. The half mark stands at
  what is only to do next, the red one only at a real problem.
- A password that was typed for one server goes when the place of the server changes.
- A list with more than eight lines gets a box that scrolls by itself, also with the keys. Mistakes stand
  above what is only left out.

## Motion

Short and rare: a tenth of a second when a control changes. No blinking text cursor and nothing that
moves without end. When macOS asks for less motion, there is none.
