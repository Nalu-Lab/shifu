# Updates / 更新记录

[Back to Shifu](../README.md)　[中文](#中文)

## 0.4.45 preview · December 31, 2026

- **Clicking from one split pane to another no longer resizes the terminals.** When an agent asks with `shifu ask --you`, the question and its buttons now stand in the pane of the conversation that asked. Before, each click into another pane resized every terminal, and the first drag to select text selected nothing. Two conversations side by side that both ask each show their own. An approval or the agent's own menu still comes first and shows alone, and the question's place stays empty meanwhile.
- **On a busy Mac, a message to an agent is less likely to stay in its input box unsent.** Shifu looked once, after 0.3 seconds, and gave up without pressing Enter when the box did not show the message yet. It now keeps looking for about three seconds, and presses Enter once the box shows the whole message and nothing else. An agent slower than that is as before: the message stays in the box, is not sent by itself, and the sender is told.
- **The phone page shows the questions agents ask you.** The list marks a conversation with a question waiting for you; open it, and the question and every option stand above the terminal. You answer as before, by typing in the terminal or in the reply field at the bottom. A sleeping conversation still cannot be opened on the phone: read its question on the Mac. This needs the app on the Mac updated and remote access restarted once; a page opened through a relay also needs the web files on the relay server updated, and then a reload on the phone. Send or copy anything half typed there first.
- **If you come from 0.4.43 or earlier:** a question asked with `shifu ask --you` can be answered with its buttons in the open chat; a question at the end of an agent's reply stays on its conversation's row (“Asked earlier: …”); a finished task can go to Past Tasks without your sign-off, and only one whose latest sign-off asks for changes stays; Shifu looks for a new version about once a day while it stays open, and only tells you; a typed answer or reply is kept until Shifu has taken it. See the [0.4.44 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.44-preview.1).
- **If you come from 0.4.42 or earlier:** **Close … conversations waiting on a reply** in Process Monitor no longer loses a half-typed reply, the Answer drawer no longer closes while you type a next message in it, and **Open in Finder** only shows and never starts anything; a sleeping conversation you only looked at, and Codex histories that Codex has compressed, no longer keep a task out of Past Tasks; one you opened before the update still has to finish a turn first. See the [0.4.43 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.43-preview.1).
- **If you come from 0.4.41 or earlier:** on a Mac, Shifu tries to let a Codex conversation have 4,096 files open instead of 256 (or what the system allows if that is less; it starts all the same if that fails), so hooks and commands in long conversations should no longer fail to start with "Too many open files" as easily. Conversations that were open before the update get this once they are started again or resumed; send or copy what you typed in them first. See the [0.4.42 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.42-preview.1).
- **If you come from 0.4.40 or earlier:** a finished task can move to Past Tasks from its menu, and when Shifu wakes a sleeping conversation it first makes sure the original one is back, and only then delivers a message (in the rare case that Codex offers no proof, it waits 30 seconds and checks the program and the empty input box instead). If a conversation fell asleep before the update and asked its question only at the end of a long reply, Shifu cannot see that question, so look yourself before you move its task. See the [0.4.41 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.41-preview.1).
- **If you come from 0.4.39 or earlier and have started agents in a terminal of your own (the `shifu` workbench, `shifu new` without `--task`, `shifu qwen`), look once at `~/.shifu/settings.json`:** an older version may have written `"agent_permissions": "bypass"` there by itself, which lets agents edit files and run commands without asking. If you did not choose it, change it to `"own"`. Conversations that print a lot for a long time should also take less memory, and `shifu end` and automatic sleep recognize the empty input box of the current Codex. See the [0.4.40 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.40-preview.1).
- **If you come from 0.4.38 or earlier:** computer use keeps working in conversations that are older than your last Mac login, and the screen is checked for a lock just before each read or action is sent. A conversation that uses computer use over MCP gets these checks once it is started again or resumed; if it runs a `shifu` you installed separately, install that again from this package first. Send or copy what you typed in it before you start it again. A task with several conversations has a one-line heading in the sidebar, and a click on the heading of the task you are in only folds or unfolds it. See the [0.4.39 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.39-preview.1).
- **Before you update from 0.4.37 or earlier: take care of replies you typed on the phone page and have not sent.** After the update you load the page again on your phone once to get the corrected one, and that clears what is typed on it. So first make sure that every reply was sent: it was only when the field is empty again. Do not go back to the list before that, and if the field does not empty, copy the text to another app such as Notes. If you are back on the list, the text is out of sight but still there: turn the phone sideways, and the field comes up beside the list. If it does not, as on a small phone, make the page smaller in the browser's menu, for example 75%, and copy the text from there. Until you have it, do not tap that conversation, sign out (or "忘记此设备", Forget This Device), pair again or close the page, and if the page asks whether to clear the reply, cancel. **If you cannot get the text on the screen and still need it, do not load the page again yet.** On the corrected page, opening a conversation and signing out ask before they clear a typed reply; loading the page again still clears it. If you open the page through a relay server of your own, or installed the remote gateway separately in `~/.shifu/remote`, update the page there first and then load it again; until then it behaves as before. See the [0.4.38 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.38-preview.1).
- **Before you update from 0.4.36 or earlier: send any reply you typed in Shifu and have not sent, or copy each one to another app such as Notes**, and save a task's goal you are editing. The update restarts Shifu, and those versions drop such text without asking. Since 0.4.37 Update and Restart says first which ones there are, and the next start shows them in a notice in the sidebar; if Shifu cannot keep them, it tells you before it updates.
- **Before you update from 0.4.34 or earlier: copy the computer-use screenshots you want to keep to a folder of your own, outside `~/.shifu`.** Since 0.4.35 Shifu deletes them after 7 days; before that it kept them forever. The first clean-up after the update permanently removes the screenshots in `~/.shifu/computer/screenshots/` that are older than 7 days, and renaming or editing one where it is does not reliably keep it. It runs when the background process of computer use starts, and once a day while that runs; the [0.4.35 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1) say exactly which files it takes. If you already have 0.4.35 or later, nothing changes.
- **If you come from 0.4.36 or earlier, the sidebar is new.** Each row under your projects says whether it needs you, and what was said last if it changed in the last 12 hours; Waiting for you has two groups, Needs you and Finished: see the [0.4.37 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.37-preview.1). From 0.4.35 or earlier, Waiting for you is behind the bell at the left edge, and by default a question leaves it once you have seen it: see the [0.4.36 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.36-preview.1).
- Known issues: if signing out on the phone page does not finish and the field stays off, load the page again. If you rename a bot while the sidebar is hidden and the new name is refused, for example because it is too long, nothing says so and the old name comes back. A conversation you open can take the keyboard from a text box you went to while it was opening. If a message is waiting for a Codex conversation and you type `/new` there, it can go into the new conversation, as in earlier versions.
- A `shifu` command-line tool you installed separately (for example `~/.cargo/bin/shifu`) is not updated with the app: install it again from this release's package. One from 0.4.35 to 0.4.44 still works, but without this version's fixes. Once an older one has written to a conversation, a `shifu ask --you` question you have not answered there can be gone.
- **After you update from 0.4.34 or earlier:** if you use remote access, turn it off and on once under Remote Connection so that the new version takes over, and tick Start at login again if you use it. A question an agent asked with `shifu ask --you` before the update still goes when that agent's next turn begins, or when you open its conversation while that is asleep. If you skipped versions, the [notes of those in between](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md) say what else changed.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every macOS permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md). Since 0.4.19 an agent also needs your approval before it uses the computer, in a Shifu conversation for each task; coming from an older version, an agent that uses the `shifu computer` command in a conversation that stayed open through the update can ask for it only after that conversation is started again or resumed (send or copy what you typed in its input box first).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.44 preview · December 31, 2026

- **A question an agent asks you can be answered with its buttons in the open chat.** When an agent asks with `shifu ask --you`, the question, its options (at most four buttons) and **Other…** now also stand under the terminal, from the end of the turn that asked until it is answered, taken back or replaced by a newer one, or you write in that conversation, also once you have read it. Only Claude and Codex conversations that are awake get the buttons; any other shows the question. Typing the answer in the terminal works as before, and the keyboard stays there; an approval or the agent's own menu comes first and shows alone. An answer half typed stays with its conversation when you switch tabs. With split panes it stands under all of them and belongs to the conversation in use; while such a question is open, clicking from one pane to another resizes the terminals, and the first drag to select text may select nothing: drag again. The phone page has no such buttons: read the question in the terminal there and type the answer. Shifu also tells agents, as they start, to ask for a choice or a permission only this way and not to repeat it at the end of the reply. **Show in Waiting for you** under the terminal is gone; a reply you have read can still be marked as unread with a right-click, except while the agent is working.
- **A question at the end of an agent's reply is no longer buried by what comes after it.** A background task that finishes, or another conversation's message, starts the agent's next turn, and the question it had just asked you used to leave the sidebar. The conversation's own row now says “Asked earlier: …” until you write in that conversation, press × beside it, or the agent asks you something newer. While the conversation waits on an approval, a menu or a question with buttons, the row says that first and the earlier question is on hover. The count of Waiting for you and the notifications are unchanged.
- **A finished task can go to Past Tasks without your sign-off.** Once a conversation had signed a task off, it used to wait for you to sign too. Now it does not; a task whose latest sign-off asks for changes, whoever gave it, stays in the list. The other conditions are as before: a question left open keeps a task in the list, for example. A task you moved before this update that both a conversation and you had signed may come back to the list once; move it again.
- **Shifu also tells you about a new version while it stays open.** It used to look only just after it opened. Now it looks about once a day, and still only tells you: it never installs by itself, and with the update check turned off in the settings it does not look.
- **A typed answer or reply is kept until Shifu has taken it.** If Shifu closed just after you pressed Send, the text could be lost; now the next start shows it in a notice.
- **If you come from 0.4.42 or earlier:** **Close … conversations waiting on a reply** in Process Monitor no longer loses a half-typed reply, the Answer drawer no longer closes while you type a next message in it, and **Open in Finder** only shows and never starts anything; a sleeping conversation you only looked at, and Codex histories that Codex has compressed, no longer keep a task out of Past Tasks; one you opened before the update still has to finish a turn first. See the [0.4.43 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.43-preview.1).
- **If you come from 0.4.41 or earlier:** on a Mac, Shifu tries to let a Codex conversation have 4,096 files open instead of 256 (or what the system allows if that is less; it starts all the same if that fails), so hooks and commands in long conversations should no longer fail to start with "Too many open files" as easily. Conversations that were open before the update get this once they are started again or resumed; send or copy what you typed in them first. See the [0.4.42 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.42-preview.1).
- **If you come from 0.4.40 or earlier:** a finished task can move to Past Tasks from its menu, and when Shifu wakes a sleeping conversation it first makes sure the original one is back, and only then delivers a message (in the rare case that Codex offers no proof, it waits 30 seconds and checks the program and the empty input box instead). If a conversation fell asleep before the update and asked its question only at the end of a long reply, Shifu cannot see that question, so look yourself before you move its task. See the [0.4.41 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.41-preview.1).
- **If you come from 0.4.39 or earlier and have started agents in a terminal of your own (the `shifu` workbench, `shifu new` without `--task`, `shifu qwen`), look once at `~/.shifu/settings.json`:** an older version may have written `"agent_permissions": "bypass"` there by itself, which lets agents edit files and run commands without asking. If you did not choose it, change it to `"own"`. Conversations that print a lot for a long time should also take less memory, and `shifu end` and automatic sleep recognize the empty input box of the current Codex. See the [0.4.40 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.40-preview.1).
- **If you come from 0.4.38 or earlier:** computer use keeps working in conversations that are older than your last Mac login, and the screen is checked for a lock just before each read or action is sent. A conversation that uses computer use over MCP gets these checks once it is started again or resumed; if it runs a `shifu` you installed separately, install that again from this package first. Send or copy what you typed in it before you start it again. A task with several conversations has a one-line heading in the sidebar, and a click on the heading of the task you are in only folds or unfolds it. See the [0.4.39 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.39-preview.1).
- **Before you update from 0.4.37 or earlier: take care of replies you typed on the phone page and have not sent.** After the update you load the page again on your phone once to get the corrected one, and that clears what is typed on it. So first make sure that every reply was sent: it was only when the field is empty again. Do not go back to the list before that, and if the field does not empty, copy the text to another app such as Notes. If you are back on the list, the text is out of sight but still there: turn the phone sideways, and the field comes up beside the list. If it does not, as on a small phone, make the page smaller in the browser's menu, for example 75%, and copy the text from there. Until you have it, do not tap that conversation, sign out (or "忘记此设备", Forget This Device), pair again or close the page, and if the page asks whether to clear the reply, cancel. **If you cannot get the text on the screen and still need it, do not load the page again yet.** On the corrected page, opening a conversation and signing out ask before they clear a typed reply; loading the page again still clears it. If you open the page through a relay server of your own, or installed the remote gateway separately in `~/.shifu/remote`, update the page there first and then load it again; until then it behaves as before. See the [0.4.38 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.38-preview.1).
- **Before you update from 0.4.36 or earlier: send any reply you typed in Shifu and have not sent, or copy each one to another app such as Notes**, and save a task's goal you are editing. The update restarts Shifu, and those versions drop such text without asking. Since 0.4.37 Update and Restart says first which ones there are, and the next start shows them in a notice in the sidebar; if Shifu cannot keep them, it tells you before it updates.
- **Before you update from 0.4.34 or earlier: copy the computer-use screenshots you want to keep to a folder of your own, outside `~/.shifu`.** Since 0.4.35 Shifu deletes them after 7 days; before that it kept them forever. The first clean-up after the update permanently removes the screenshots in `~/.shifu/computer/screenshots/` that are older than 7 days, and renaming or editing one where it is does not reliably keep it. It runs when the background process of computer use starts, and once a day while that runs; the [0.4.35 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1) say exactly which files it takes. If you already have 0.4.35 or later, nothing changes.
- **If you come from 0.4.36 or earlier, the sidebar is new.** Each row under your projects says whether it needs you, and what was said last if it changed in the last 12 hours; Waiting for you has two groups, Needs you and Finished: see the [0.4.37 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.37-preview.1). From 0.4.35 or earlier, Waiting for you is behind the bell at the left edge, and by default a question leaves it once you have seen it: see the [0.4.36 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.36-preview.1).
- Known issues: if signing out on the phone page does not finish and the field stays off, load the page again. If you rename a bot while the sidebar is hidden and the new name is refused, for example because it is too long, nothing says so and the old name comes back. A conversation you open can take the keyboard from a text box you went to while it was opening. If a message is waiting for a Codex conversation and you type `/new` there, it can go into the new conversation, as in earlier versions.
- A `shifu` command-line tool you installed separately (for example `~/.cargo/bin/shifu`) is not updated with the app: install it again from this release's package. One from 0.4.35 to 0.4.43 still works, but without this version's fixes. Once an older one has written to a conversation, a `shifu ask --you` question you have not answered there can be gone.
- **After you update from 0.4.34 or earlier:** if you use remote access, turn it off and on once under Remote Connection so that the new version takes over, and tick Start at login again if you use it. A question an agent asked with `shifu ask --you` before the update still goes when that agent's next turn begins, or when you open its conversation while that is asleep. If you skipped versions, the [notes of those in between](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md) say what else changed.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every macOS permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md). Since 0.4.19 an agent also needs your approval before it uses the computer, in a Shifu conversation for each task; coming from an older version, an agent that uses the `shifu computer` command in a conversation that stayed open through the update can ask for it only after that conversation is started again or resumed (send or copy what you typed in its input box first).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.43 preview · December 30, 2026

- **Close … conversations waiting on a reply no longer loses a reply you have not sent.** This button in Process Monitor used to close a conversation together with what stood half typed in its input box. A conversation with text there, or whose input box Shifu cannot read, now stays open, and Shifu says why. Only Claude and Codex conversations are offered.
- **The Answer drawer no longer closes while you type a next message in it.** It used to close about a second after your answer, and the rest of what you typed went to the conversation under it. Now it stays open while you type a next message, for you to close. After an answer alone it still closes by itself; where Shifu cannot tell, it stays open too.
- **Open in Finder only shows, and never starts anything.** When a folder link in a terminal pointed to an app, this menu item used to start it. Shifu now only asks Finder to show an item in the folder; for an empty folder or an app, the folder or the app itself. **Open in Finder** in the menu of the `shifu` workbench does the same.
- **Past Tasks refuses less.** If you opened a sleeping conversation only to look at it and gave it nothing to do, its task can still move to Past Tasks, as while it slept; a question left open in it still keeps the task in the list, and one you opened before this update still has to finish a turn first. Codex histories that Codex has compressed can be read now, so they no longer stand in the way, and the reasons Shifu gives are clearer.
- **Inspect This Mac in Process Monitor counts compressed Codex sessions correctly**, no longer as files it cannot find.
- **When `shifu end` or automatic sleep leaves a conversation open because of its input box, it says which case it was:** what looks like unsent text, an input box it could not make out, or a terminal it could not read.
- **If you come from 0.4.41 or earlier:** on a Mac, Shifu tries to let a Codex conversation have 4,096 files open instead of 256 (or what the system allows if that is less; it starts all the same if that fails), so hooks and commands in long conversations should no longer fail to start with "Too many open files" as easily. Conversations that were open before the update get this once they are started again or resumed; send or copy what you typed in them first. See the [0.4.42 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.42-preview.1).
- **If you come from 0.4.40 or earlier:** a finished task can move to Past Tasks from its menu, and when Shifu wakes a sleeping conversation it first makes sure the original one is back, and only then delivers a message (in the rare case that Codex offers no proof, it waits 30 seconds and checks the program and the empty input box instead). If a conversation fell asleep before the update and asked its question only at the end of a long reply, Shifu cannot see that question, so look yourself before you move its task. See the [0.4.41 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.41-preview.1).
- **If you come from 0.4.39 or earlier and have started agents in a terminal of your own (the `shifu` workbench, `shifu new` without `--task`, `shifu qwen`), look once at `~/.shifu/settings.json`:** an older version may have written `"agent_permissions": "bypass"` there by itself, which lets agents edit files and run commands without asking. If you did not choose it, change it to `"own"`. Conversations that print a lot for a long time should also take less memory, and `shifu end` and automatic sleep recognize the empty input box of the current Codex. See the [0.4.40 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.40-preview.1).
- **If you come from 0.4.38 or earlier:** computer use keeps working in conversations that are older than your last Mac login, and the screen is checked for a lock just before each read or action is sent. A conversation that uses computer use over MCP gets these checks once it is started again or resumed; if it runs a `shifu` you installed separately, install that again from this package first. Send or copy what you typed in it before you start it again. A task with several conversations has a one-line heading in the sidebar, and a click on the heading of the task you are in only folds or unfolds it. See the [0.4.39 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.39-preview.1).
- **Before you update from 0.4.37 or earlier: take care of replies you typed on the phone page and have not sent.** After the update you load the page again on your phone once to get the corrected one, and that clears what is typed on it. So first make sure that every reply was sent: it was only when the field is empty again. Do not go back to the list before that, and if the field does not empty, copy the text to another app such as Notes. If you are back on the list, the text is out of sight but still there: turn the phone sideways, and the field comes up beside the list. If it does not, as on a small phone, make the page smaller in the browser's menu, for example 75%, and copy the text from there. Until you have it, do not tap that conversation, sign out (or "忘记此设备", Forget This Device), pair again or close the page, and if the page asks whether to clear the reply, cancel. **If you cannot get the text on the screen and still need it, do not load the page again yet.** On the corrected page, opening a conversation and signing out ask before they clear a typed reply; loading the page again still clears it. If you open the page through a relay server of your own, or installed the remote gateway separately in `~/.shifu/remote`, update the page there first and then load it again; until then it behaves as before. See the [0.4.38 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.38-preview.1).
- **Before you update from 0.4.36 or earlier: send any reply you typed in Shifu and have not sent, or copy each one to another app such as Notes**, and save a task's goal you are editing. The update restarts Shifu, and those versions drop such text without asking. Since 0.4.37 Update and Restart says first which ones there are, and the next start shows them in a notice in the sidebar; if Shifu cannot keep them, it tells you before it updates.
- **Before you update from 0.4.34 or earlier: copy the computer-use screenshots you want to keep to a folder of your own, outside `~/.shifu`.** Since 0.4.35 Shifu deletes them after 7 days; before that it kept them forever. The first clean-up after the update permanently removes the screenshots in `~/.shifu/computer/screenshots/` that are older than 7 days, and renaming or editing one where it is does not reliably keep it. It runs when the background process of computer use starts, and once a day while that runs; the [0.4.35 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1) say exactly which files it takes. If you already have 0.4.35 or later, nothing changes.
- **If you come from 0.4.36 or earlier, the sidebar is new.** Each row under your projects says whether it needs you, and what was said last if it changed in the last 12 hours; Waiting for you has two groups, Needs you and Finished: see the [0.4.37 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.37-preview.1). From 0.4.35 or earlier, Waiting for you is behind the bell at the left edge, and by default a question leaves it once you have seen it: see the [0.4.36 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.36-preview.1).
- Known issues: if signing out on the phone page does not finish and the field stays off, load the page again. If you rename a bot while the sidebar is hidden and the new name is refused, for example because it is too long, nothing says so and the old name comes back. A conversation you open can take the keyboard from a text box you went to while it was opening. If a message is waiting for a Codex conversation and you type `/new` there, it can go into the new conversation, as in earlier versions.
- A `shifu` command-line tool you installed separately (for example `~/.cargo/bin/shifu`) is not updated with the app: install it again from this release's package. One from 0.4.35 to 0.4.42 still works, but without this version's fixes. Once an older one has written to a conversation, a `shifu ask --you` question you have not answered there can be gone.
- **After you update from 0.4.34 or earlier:** if you use remote access, turn it off and on once under Remote Connection so that the new version takes over, and tick Start at login again if you use it. A question an agent asked with `shifu ask --you` before the update still goes when that agent's next turn begins, or when you open its conversation while that is asleep. If you skipped versions, the [notes of those in between](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md) say what else changed.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every macOS permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md). Since 0.4.19 an agent also needs your approval before it uses the computer, in a Shifu conversation for each task; coming from an older version, an agent that uses the `shifu computer` command in a conversation that stayed open through the update can ask for it only after that conversation is started again or resumed (send or copy what you typed in its input box first).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.42 preview · December 29, 2026

- **On a Mac, Codex conversations can have more files open at once.** By default macOS lets a program have only 256 files open, and Codex uses several for each tool it runs. A long conversation could use them all up, and then hooks and commands failed to start with "Too many open files". When Shifu starts or resumes a Codex conversation, it now tries to raise the limit to 4,096, or to what the system allows if that is less; a higher limit stays as it is, and if it cannot be raised, Codex starts all the same. Conversations that were open before the update get it once they are started again or resumed (send or copy what you typed in them first); a sleeping one gets it when it wakes. Other agents and the system's settings stay as they are. This is only more room: if Codex never closes its files, they can still run out, just much later.
- **If you come from 0.4.40 or earlier:** a finished task can move to Past Tasks from its menu, and when Shifu wakes a sleeping conversation it first makes sure the original one is back, and only then delivers a message (in the rare case that Codex offers no proof, it waits 30 seconds and checks the program and the empty input box instead). If a conversation fell asleep before the update and asked its question only at the end of a long reply, Shifu cannot see that question, so look yourself before you move its task; and move a sleeping task before you open it. See the [0.4.41 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.41-preview.1).
- **If you come from 0.4.39 or earlier and have started agents in a terminal of your own (the `shifu` workbench, `shifu new` without `--task`, `shifu qwen`), look once at `~/.shifu/settings.json`:** an older version may have written `"agent_permissions": "bypass"` there by itself, which lets agents edit files and run commands without asking. If you did not choose it, change it to `"own"`. Conversations that print a lot for a long time should also take less memory, and `shifu end` and automatic sleep recognize the empty input box of the current Codex. See the [0.4.40 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.40-preview.1).
- **If you come from 0.4.38 or earlier:** computer use keeps working in conversations that are older than your last Mac login, and the screen is checked for a lock just before each read or action is sent. A conversation that uses computer use over MCP gets these checks once it is started again or resumed; if it runs a `shifu` you installed separately, install that again from this package first. Send or copy what you typed in it before you start it again. A task with several conversations has a one-line heading in the sidebar, and a click on the heading of the task you are in only folds or unfolds it. See the [0.4.39 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.39-preview.1).
- **Before you update from 0.4.37 or earlier: take care of replies you typed on the phone page and have not sent.** After the update you load the page again on your phone once to get the corrected one, and that clears what is typed on it. So first make sure that every reply was sent: it was only when the field is empty again. Do not go back to the list before that, and if the field does not empty, copy the text to another app such as Notes. If you are back on the list, the text is out of sight but still there: turn the phone sideways, and the field comes up beside the list. If it does not, as on a small phone, make the page smaller in the browser's menu, for example 75%, and copy the text from there. Until you have it, do not tap that conversation, sign out (or "忘记此设备", Forget This Device), pair again or close the page, and if the page asks whether to clear the reply, cancel. **If you cannot get the text on the screen and still need it, do not load the page again yet.** On the corrected page, opening a conversation and signing out ask before they clear a typed reply; loading the page again still clears it. If you open the page through a relay server of your own, or installed the remote gateway separately in `~/.shifu/remote`, update the page there first and then load it again; until then it behaves as before. See the [0.4.38 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.38-preview.1).
- **Before you update from 0.4.36 or earlier: send any reply you typed in Shifu and have not sent, or copy each one to another app such as Notes**, and save a task's goal you are editing. The update restarts Shifu, and those versions drop such text without asking. Since 0.4.37 Update and Restart says first which ones there are, and the next start shows them in a notice in the sidebar; if Shifu cannot keep them, it tells you before it updates.
- **Before you update from 0.4.34 or earlier: copy the computer-use screenshots you want to keep to a folder of your own, outside `~/.shifu`.** Since 0.4.35 Shifu deletes them after 7 days; before that it kept them forever. The first clean-up after the update permanently removes the screenshots in `~/.shifu/computer/screenshots/` that are older than 7 days, and renaming or editing one where it is does not reliably keep it. It runs when the background process of computer use starts, and once a day while that runs; the [0.4.35 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1) say exactly which files it takes. If you already have 0.4.35 or later, nothing changes.
- **If you come from 0.4.36 or earlier, the sidebar is new.** Each row under your projects says whether it needs you, and what was said last if it changed in the last 12 hours; Waiting for you has two groups, Needs you and Finished: see the [0.4.37 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.37-preview.1). From 0.4.35 or earlier, Waiting for you is behind the bell at the left edge, and by default a question leaves it once you have seen it: see the [0.4.36 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.36-preview.1).
- Known issues: if signing out on the phone page does not finish and the field stays off, load the page again. If you rename a bot while the sidebar is hidden and the new name is refused, for example because it is too long, nothing says so and the old name comes back. A conversation you open can take the keyboard from a text box you went to while it was opening. If a message is waiting for a Codex conversation and you type `/new` there, it can go into the new conversation, as in earlier versions.
- A `shifu` command-line tool you installed separately (for example `~/.cargo/bin/shifu`) is not updated with the app: install it again from this release's package. One from 0.4.35 to 0.4.41 still works, but without this version's fixes. Once an older one has written to a conversation, a `shifu ask --you` question you have not answered there can be gone.
- **After you update from 0.4.34 or earlier:** if you use remote access, turn it off and on once under Remote Connection so that the new version takes over, and tick Start at login again if you use it. A question an agent asked with `shifu ask --you` before the update still goes when that agent's next turn begins, or when you open its conversation while that is asleep. If you skipped versions, the [notes of those in between](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md) say what else changed.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every macOS permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md). Since 0.4.19 an agent also needs your approval before it uses the computer, in a Shifu conversation for each task; coming from an older version, an agent that uses the `shifu computer` command in a conversation that stayed open through the update can ask for it only after that conversation is started again or resumed (send or copy what you typed in its input box first).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.41 preview · December 29, 2026

- **A finished task can move to Past Tasks.** Choose Move to Past Tasks in the task's menu, and it leaves the list for Past Tasks under the same project, where you can still read summaries of its latest handoffs, open the links to local files that Shifu recognizes in them (or look in Finder for the others), and return it to the Task List at any time. Only what this Mac shows changes: conversations, files and sign-offs stay as they are. A task with an unanswered question, unsent text, an undelivered message or a program still running cannot move, nor can one that Shifu is unable to check. That includes every task with an agent other than Claude or Codex, and one whose conversation ended without going to sleep: open that conversation again and let it finish a turn first. Move a sleeping task before you open it: once opened, it has to finish another turn first. If a conversation fell asleep before this update and asked its question only at the end of a long reply, Shifu cannot see that question, so look yourself before you move it. A moved task stays there until something in it needs you, a new message comes or its members change, then it returns to the list by itself; when Shifu cannot check it for a moment, it shows in the list until it can.
- **When Shifu wakes a sleeping conversation, it first makes sure that the original one is back, and only then delivers a message.** However long the start takes, the message arrives once the conversation is back. In the rare case that Codex offers no proof of which conversation is back, Shifu waits the full 30 seconds, checks that it is still the program it started itself and that the input box is empty, and then delivers. If the agent quits right after it starts, the conversation still counts as asleep and you can try again, where it used to end up as exited; and a wake-up from a background program finds the agent's command too. For a message that has to wait in the queue, `shifu tell` and the like now say whether it was Not queued, Queued, Delivery unconfirmed or Received. With Delivery unconfirmed it may still be on its way or already there: check `shifu inbox <conversation> <id>` and look at that conversation, and do not send it again before you know, or it may arrive twice.
- When Shifu opens, it checks the Codex conversations in progress for questions to you first, and no longer reads the rest of the history before that.
- Shifu should need less memory and processor time. Terminals of tasks you left are let go as soon as they are disconnected; when the Mac is short of memory, fewer background terminals are kept (not at the cost of one where Shifu sees unsent text, scrolling back with the wheel, or a file being dropped; the limits of six terminals and ten minutes stay as they were). Going back to one reconnects it, which takes a moment longer; the conversation itself keeps running. A long text preview reads only the beginning that it shows; a closed file tab no longer keeps images and PDFs; and automatic sleep looks for running programs first, and if there are any, does not read the whole Codex transcript. This was measured with made-up data only, not in the installed app.
- Process Monitor has Inspect This Mac: when you click it, it adds up how much disk space Codex sessions take, how much of that belongs to conversations Shifu can match, and the attachments and computer-use screenshots. It looks only at the size, identity and modification time of files, at the session numbers, paths and parent links in Codex's own index, and at this Mac's identifier (which stays on this Mac), reads no conversation and deletes nothing. When a reading is incomplete it says so and keeps the last complete one.
- On a Mac with the sidebar hidden, the window buttons no longer cover the "Since you looked" row.
- **If you come from 0.4.39 or earlier and have started agents in a terminal of your own (the `shifu` workbench, `shifu new` without `--task`, `shifu qwen`), look once at `~/.shifu/settings.json`:** an older version may have written `"agent_permissions": "bypass"` there by itself, which lets agents edit files and run commands without asking. If you did not choose it, change it to `"own"`. Conversations that print a lot for a long time should also take less memory, and `shifu end` and automatic sleep recognize the empty input box of the current Codex. See the [0.4.40 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.40-preview.1).
- **If you come from 0.4.38 or earlier:** computer use keeps working in conversations that are older than your last Mac login, and the screen is checked for a lock just before each read or action is sent. A conversation that uses computer use over MCP gets these checks once it is started again or resumed; if it runs a `shifu` you installed separately, install that again from this package first. Send or copy what you typed in it before you start it again. A task with several conversations has a one-line heading in the sidebar, and a click on the heading of the task you are in only folds or unfolds it. See the [0.4.39 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.39-preview.1).
- **Before you update from 0.4.37 or earlier: take care of replies you typed on the phone page and have not sent.** After the update you load the page again on your phone once to get the corrected one, and that clears what is typed on it. So first make sure that every reply was sent: it was only when the field is empty again. Do not go back to the list before that, and if the field does not empty, copy the text to another app such as Notes. If you are back on the list, the text is out of sight but still there: turn the phone sideways, and the field comes up beside the list. If it does not, as on a small phone, make the page smaller in the browser's menu, for example 75%, and copy the text from there. Until you have it, do not tap that conversation, sign out (or "忘记此设备", Forget This Device), pair again or close the page, and if the page asks whether to clear the reply, cancel. **If you cannot get the text on the screen and still need it, do not load the page again yet.** On the corrected page, opening a conversation and signing out ask before they clear a typed reply; loading the page again still clears it. If you open the page through a relay server of your own, or installed the remote gateway separately in `~/.shifu/remote`, update the page there first and then load it again; until then it behaves as before. See the [0.4.38 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.38-preview.1).
- **Before you update from 0.4.36 or earlier: send any reply you typed in Shifu and have not sent, or copy each one to another app such as Notes**, and save a task's goal you are editing. The update restarts Shifu, and those versions drop such text without asking. Since 0.4.37 Update and Restart says first which ones there are, and the next start shows them in a notice in the sidebar; if Shifu cannot keep them, it tells you before it updates.
- **Before you update from 0.4.34 or earlier: copy the computer-use screenshots you want to keep to a folder of your own, outside `~/.shifu`.** Since 0.4.35 Shifu deletes them after 7 days; before that it kept them forever. The first clean-up after the update permanently removes the screenshots in `~/.shifu/computer/screenshots/` that are older than 7 days, and renaming or editing one where it is does not reliably keep it. It runs when the background process of computer use starts, and once a day while that runs; the [0.4.35 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1) say exactly which files it takes. If you already have 0.4.35 or later, nothing changes.
- **If you come from 0.4.36 or earlier, the sidebar is new.** Each row under your projects says whether it needs you, and what was said last if it changed in the last 12 hours; Waiting for you has two groups, Needs you and Finished: see the [0.4.37 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.37-preview.1). From 0.4.35 or earlier, Waiting for you is behind the bell at the left edge, and by default a question leaves it once you have seen it: see the [0.4.36 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.36-preview.1).
- Known issues: if signing out on the phone page does not finish and the field stays off, load the page again. If you rename a bot while the sidebar is hidden and the new name is refused, for example because it is too long, nothing says so and the old name comes back. A conversation you open can take the keyboard from a text box you went to while it was opening. If a message is waiting for a Codex conversation and you type `/new` there, it can go into the new conversation, as in earlier versions.
- A `shifu` command-line tool you installed separately (for example `~/.cargo/bin/shifu`) is not updated with the app: install it again from this release's package. One from 0.4.35 to 0.4.40 still works, but without this version's fixes. Once an older one has written to a conversation, a `shifu ask --you` question you have not answered there can be gone.
- **After you update from 0.4.34 or earlier:** if you use remote access, turn it off and on once under Remote Connection so that the new version takes over, and tick Start at login again if you use it. A question an agent asked with `shifu ask --you` before the update still goes when that agent's next turn begins, or when you open its conversation while that is asleep. If you skipped versions, the [notes of those in between](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md) say what else changed.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every macOS permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md). Since 0.4.19 an agent also needs your approval before it uses the computer, in a Shifu conversation for each task; coming from an older version, an agent that uses the `shifu computer` command in a conversation that stayed open through the update can ask for it only after that conversation is started again or resumed (send or copy what you typed in its input box first).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.40 preview · December 27, 2026

- **Agents you start directly in a terminal no longer go into no-confirmation mode by themselves.** Even with Agent's own settings chosen in the app, `shifu qwen`, or `shifu new` without `--task`, run in a terminal of your own could start an agent that edits files and runs commands without asking. Agents started from the app are not affected. **If you have used these commands, look once at `~/.shifu/settings.json`:** an older version may have written `"agent_permissions": "bypass"` there by itself, and this version does not change it for you; to have each agent's own settings decide when it asks, change it to `"own"`. A `shifu` command you installed separately has this fix only once you install it again.
- **Conversations that print a lot for a long time should take less memory.** While a terminal prints without a pause, Shifu waits until the window has written one batch before it fetches the next. In a test program the window kept much less memory this way, but conversations that keep redrawing the screen used a little more processor time, about 1–2% of one core for each; quiet terminals cost the same. It has not been measured in the installed app yet.
- Other places should take less memory too. Conversation search keeps a limited amount of text in memory and reads the rest from the transcripts when you search, which can take a moment longer for very long ones; while you edit a search the running one finishes and only the newest one waits. Files dropped together are read and copied one at a time, and when one cannot be saved, the ones after it are not copied (a file above 100 MB is still not copied; its own path is used where there is one). A new regular memory reading no longer starts while the last one is still running.
- `shifu end` and automatic sleep recognize the empty input box between two lines in the current Codex, and no longer refuse because they take it for typed text. A conversation with unsent text in the box still stays, and one whose Codex helper programs are still running still does not go to sleep by itself.
- For those who build Shifu from source: `cargo test`, `check` and `clippy` for the command line, the app and the remote service, and the Clippy script, count toward the build cache limit that all worktrees share when you run them directly through `scripts/dev/isolated-test.sh`, unless you name an output folder or a Cargo configuration yourself. The scan of all open files is skipped when nothing needs to go. `scripts/dev/check-frontend.sh` checks a committed desktop frontend once and removes the dependencies and build files it made.
- **If you come from 0.4.38 or earlier:** computer use keeps working in conversations that are older than your last Mac login, and the screen is checked for a lock just before each read or action is sent. A conversation that uses computer use over MCP gets these checks once it is started again or resumed; if it runs a `shifu` you installed separately, install that again from this package first. Send or copy what you typed in it before you start it again. A task with several conversations has a one-line heading in the sidebar, and a click on the heading of the task you are in only folds or unfolds it. See the [0.4.39 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.39-preview.1).
- **Before you update from 0.4.37 or earlier: take care of replies you typed on the phone page and have not sent.** After the update you load the page again on your phone once to get the corrected one, and that clears what is typed on it. So first make sure that every reply was sent: it was only when the field is empty again. Do not go back to the list before that, and if the field does not empty, copy the text to another app such as Notes. If you are back on the list, the text is out of sight but still there: turn the phone sideways, and the field comes up beside the list. If it does not, as on a small phone, make the page smaller in the browser's menu, for example 75%, and copy the text from there. Until you have it, do not tap that conversation, sign out (or "忘记此设备", Forget This Device), pair again or close the page, and if the page asks whether to clear the reply, cancel. **If you cannot get the text on the screen and still need it, do not load the page again yet.** On the corrected page, opening a conversation and signing out ask before they clear a typed reply; loading the page again still clears it. If you open the page through a relay server of your own, or installed the remote gateway separately in `~/.shifu/remote`, update the page there first and then load it again; until then it behaves as before. See the [0.4.38 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.38-preview.1).
- **Before you update from 0.4.36 or earlier: send any reply you typed in Shifu and have not sent, or copy each one to another app such as Notes**, and save a task's goal you are editing. The update restarts Shifu, and those versions drop such text without asking. Since 0.4.37 Update and Restart says first which ones there are, and the next start shows them in a notice in the sidebar; if Shifu cannot keep them, it tells you before it updates.
- **Before you update from 0.4.34 or earlier: copy the computer-use screenshots you want to keep to a folder of your own, outside `~/.shifu`.** Since 0.4.35 Shifu deletes them after 7 days; before that it kept them forever. The first clean-up after the update permanently removes the screenshots in `~/.shifu/computer/screenshots/` that are older than 7 days, and renaming or editing one where it is does not reliably keep it. It runs when the background process of computer use starts, and once a day while that runs; the [0.4.35 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1) say exactly which files it takes. If you already have 0.4.35 or later, nothing changes.
- **If you come from 0.4.36 or earlier, the sidebar is new.** Each row under your projects says whether it needs you, and what was said last if it changed in the last 12 hours; Waiting for you has two groups, Needs you and Finished: see the [0.4.37 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.37-preview.1). From 0.4.35 or earlier, Waiting for you is behind the bell at the left edge, and a question leaves it once you have seen it: see the [0.4.36 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.36-preview.1).
- Known issues: if signing out on the phone page does not finish and the field stays off, load the page again. If you rename a bot while the sidebar is hidden and the new name is refused, for example because it is too long, nothing says so and the old name comes back. A conversation you open can take the keyboard from a text box you went to while it was opening.
- A `shifu` command-line tool you installed separately (for example `~/.cargo/bin/shifu`) is not updated with the app: install it again from this release's package. One from 0.4.35 to 0.4.39 still works, but without this version's fixes. Once an older one has written to a conversation, a `shifu ask --you` question you have not answered there can be gone.
- **After you update from 0.4.34 or earlier:** if you use remote access, turn it off and on once under Remote Connection so that the new version takes over, and tick Start at login again if you use it. A question an agent asked with `shifu ask --you` before the update still goes when that agent's next turn begins, or when you open its conversation while that is asleep. If you skipped versions, the [notes of those in between](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md) say what else changed.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every macOS permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md). Since 0.4.19 an agent also needs your approval before it uses the computer, in a Shifu conversation for each task; coming from an older version, an agent that uses the `shifu computer` command in a conversation that stayed open through the update can ask for it only after that conversation is started again or resumed (send or copy what you typed in its input box first).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.39 preview · December 27, 2026

- **Computer use keeps working in conversations that are older than your last Mac login.** When you had logged out and in without restarting the Mac, `shifu computer` often could not reach its helper in the conversations opened before that, or lost it after one step. Now it goes on working there, and when the helper really cannot start, the error says why and what to do.
- Computer use checks later and more often. Every read and action, each look while it waits for something on the screen included, is checked for a locked screen once the helper is ready and just before it is sent; such a wait ends at its next look after the screen locks. In a conversation outside the Mac's desktop session, such as one started over SSH, nothing is read or sent when macOS does not say whether the screen is locked. A foreground or clipboard request is also checked again for whether you are using the Mac. Before, that last check could come ahead of the helper's start, and a click of yours in between could go unnoticed. When a later step is refused, the answer still says what was already done. A conversation that uses computer use over MCP gets these checks once it is started again or resumed; send or copy what you typed in it before you start it again.
- A task with several conversations keeps a one-line heading in the sidebar. The line with their states (such as "Exited +3") and the message preview under it are gone. While the task is folded, point at its name to see the states, or the message of the conversation that waits for you. A click on the heading of the task you are in now only folds or unfolds it; in a team's task, unfold it and click the lead to get back to the lead.
- For those who build Shifu from source: automatic builds clean up their caches when all of them together are above 8 GiB, and each one after 3 idle days. Those of removed worktrees go first, whatever their size and age. A cache that is in use or cannot be checked stays.
- **Before you update from 0.4.37 or earlier: take care of replies you typed on the phone page and have not sent.** After the update you load the page again on your phone once to get the corrected one, and that clears what is typed on it. So first make sure that every reply was sent: it was only when the field is empty again. Do not go back to the list before that, and if the field does not empty, copy the text to another app such as Notes. If you are back on the list, the text is out of sight but still there: turn the phone sideways, and the field comes up beside the list. If it does not, as on a small phone, make the page smaller in the browser's menu, for example 75%, and copy the text from there. Until you have it, do not tap that conversation, sign out, pair again or close the page, and if the page asks whether to clear the reply, cancel. **If you cannot get the text on the screen and still need it, do not load the page again yet.** On the corrected page, opening a conversation and signing out ask before they clear a typed reply; loading the page again still clears it. If you open the page through a relay server of your own, or installed the remote gateway separately in `~/.shifu/remote`, update the page there first and then load it again; until then it behaves as before. See the [0.4.38 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.38-preview.1).
- **Before you update from 0.4.36 or earlier: send any reply you typed in Shifu and have not sent, or copy each one to another app such as Notes**, and save a task's goal you are editing. The update restarts Shifu, and those versions drop such text without asking. Since 0.4.37 Update and Restart says first which ones there are, and the next start shows them in a notice in the sidebar; if Shifu cannot keep them, it tells you before it updates.
- **Before you update from 0.4.34 or earlier: copy the computer-use screenshots you want to keep to a folder of your own, outside `~/.shifu`.** Since 0.4.35 Shifu deletes them after 7 days; before that it kept them forever. The first clean-up after the update permanently removes the screenshots in `~/.shifu/computer/screenshots/` that are older than 7 days, and renaming or editing one where it is does not reliably keep it. It runs when the background process of computer use starts, and once a day while that runs; the [0.4.35 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1) say exactly which files it takes. If you already have 0.4.35 or later, nothing changes.
- **If you come from 0.4.36 or earlier, the sidebar is new.** Each row under your projects says whether it needs you, and what was said last if it changed in the last 12 hours; Waiting for you has two groups, Needs you and Finished: see the [0.4.37 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.37-preview.1). From 0.4.35 or earlier, Waiting for you is behind the bell at the left edge, and a question leaves it once you have seen it: see the [0.4.36 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.36-preview.1).
- Known issues: if signing out on the phone page does not finish and the field stays off, load the page again. If you rename a bot while the sidebar is hidden and the new name is refused, for example because it is too long, nothing says so and the old name comes back. A conversation you open can take the keyboard from a text box you went to while it was opening.
- A `shifu` command-line tool you installed separately (for example `~/.cargo/bin/shifu`) is not updated with the app: install it again from this release's package. One from 0.4.35 to 0.4.38 works as before, without this version's fixes. Once an older one has written to a conversation, a `shifu ask --you` question you have not answered there can be gone.
- **After you update from 0.4.34 or earlier:** if you use remote access, turn it off and on once under Remote Connection so that the new version takes over, and tick Start at login again if you use it. A question an agent asked with `shifu ask --you` before the update still goes when that agent's next turn begins, or when you open its conversation while that is asleep. If you skipped versions, the [notes of those in between](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md) say what else changed.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every macOS permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md). Since 0.4.19 an agent also needs your approval before it uses the computer, in a Shifu conversation for each task; coming from an older version, an agent that uses the `shifu computer` command in a conversation that stayed open through the update can ask for it only after that conversation is started again or resumed.

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.38 preview · December 25, 2026

- **The phone page no longer drops a reply you typed and have not sent.** When the connection was gone and you opened the same conversation again while the page reconnected, the field was emptied without a question; every version since 0.4.0 did that. Now the text stays. The page asks first when you open another conversation, open one again that has ended, or sign out, and while it signs out nothing can be typed. **Load the page again on your phone once after the update**; send what you typed there first. If you open it through a relay server of your own, or installed the remote gateway separately in `~/.shifu/remote`, the page there needs updating too.
- Fixed: a click on the title of a local file in a Codex reply opens the file menu also when the link carries this Mac's hostname. Before, nothing happened.
- **Before you update from 0.4.36 or earlier: send or copy any reply you typed in Shifu and have not sent**, and save a task's goal you are editing. The update restarts Shifu, and those versions drop such text without asking. Since 0.4.37 Update and Restart says first which ones there are, and the next start shows them in a notice in the sidebar.
- **Before you update from 0.4.34 or earlier: copy the computer-use screenshots you want to keep to a folder of your own, outside `~/.shifu`.** Since 0.4.35 Shifu deletes them after 7 days; before that it kept them forever. The first clean-up after the update permanently removes the screenshots in `~/.shifu/computer/screenshots/` that are older than 7 days, and renaming or editing one where it is does not reliably keep it. It runs when the background process of computer use starts, and once a day while that runs; the [0.4.35 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1) say exactly which files it takes. If you already have 0.4.35 or later, nothing changes.
- **If you come from 0.4.36 or earlier, the sidebar is new.** Each row under your projects says whether it needs you and what was said last, and Waiting for you has two groups, Needs you and Finished: see the [0.4.37 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.37-preview.1). From 0.4.35 or earlier, Waiting for you is behind the bell at the left edge, and a question leaves it once you have seen it: see the [0.4.36 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.36-preview.1).
- Known issues: if you rename a bot while the sidebar is hidden and the new name is refused, for example because it is too long, nothing says so and the old name comes back. A conversation you open can take the keyboard from a text box you went to while it was opening.
- A `shifu` command-line tool you installed separately (for example `~/.cargo/bin/shifu`) is not updated with the app: install it again from this release's package. One from 0.4.35 to 0.4.37 works as before, without this version's fixes. Once an older one has written to a conversation, a `shifu ask --you` question you have not answered there can be gone.
- **After you update from 0.4.34 or earlier:** if you use remote access, turn it off and on once under Remote Connection so that the new version takes over, and tick Start at login again if you use it. A question an agent asked with `shifu ask --you` before the update still goes when that agent's next turn begins, or when you open its conversation while that is asleep. If you skipped versions, the [notes of those in between](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md) say what else changed.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every macOS permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md). Since 0.4.19 an agent also needs your approval before it uses the computer, in a Shifu conversation for each task; coming from an older version, an agent that uses the `shifu computer` command in a conversation that stayed open through the update can ask for it only after that conversation is started again or resumed.

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.37 preview · December 25, 2026

- **Before you update: send or copy any reply you typed in Shifu and have not sent.** The update restarts Shifu, and the version you have now drops such a reply, or a task's goal you have not saved, without asking. From this version on, Update and Restart says first which ones there are, and installs nothing until you decide; and however Shifu closed, for an update, with ⌘Q or by a crash, the next start shows them in a notice in the sidebar. They are never sent by themselves.
- **Before you update from 0.4.34 or earlier: copy the computer-use screenshots you want to keep to a folder of your own, outside `~/.shifu`.** Since 0.4.35 Shifu deletes them after 7 days; before that it kept them forever. The first clean-up after the update permanently removes the screenshots in `~/.shifu/computer/screenshots/` that are older than 7 days, and renaming or editing one where it is does not reliably keep it. It runs when the background process of computer use starts, and once a day while that runs; the [0.4.35 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1) say exactly which files it takes. If you already have 0.4.35 or later, nothing changes.
- **Each row under your projects says whether it needs you, and what was said last.** A row is bold exactly while its conversation is in Waiting for you. One that changed in the last 12 hours has a second line, with what it asks or how its last reply begins; an older one takes one line, so more fit on the screen. A folded task names the conversation that needs you most, and a click opens that one (a Team task opens its lead); a folded project says how many wait. A task you opened no longer folds when you open another. The folder, the branch and the state are on hover now.
- **Waiting for you has two groups, Needs you and Finished, and Mark all read puts away everything that is finished.** It touches no question and no approval. A question keeps its answers in view; on a finished row Continue, Reply… and Not now show under the pointer, and a click in their first 0.6 seconds still opens the conversation. Rows no longer slide away under a press: while the pointer is over the list, one you have dealt with leaves its place empty, and what arrives shows once the pointer leaves. Reply… opens its field in the row, and the rows below make room for it. Stop… is gone, because Reply… and No… take any words of yours.
- **A question in Waiting for you can be read whole.** Two lines used to hide the last words of most questions; now only one over 160 characters loses its beginning, and one that comes with an approval still takes two lines at most. What a finished conversation says starts at the beginning of its last line (up to 1,000 characters), no longer in the middle of a word; one that finished before this update changes at its next turn.
- Fixed, all three known since 0.4.36: a conversation you mark as unread while you are in it keeps that mark when Shifu restarts (one marked before this update can still lose it this once); a Not now that ended while the Mac was asleep is back within 15 seconds after it wakes; and a question without a question mark ("Choose a branch") that Claude asks with its question tool is no longer taken for a finished reply.
- Fixed: a turn that was cut short, or failed before it said a word, no longer shows the reply of the turn before it as its own; an opencode conversation that stays open through the update does so once it is started again. A reply that takes the place of one you had read counts as new. A click on another conversation of a Team task opens that one; it could open the lead instead. What you typed is no longer dropped when you start to edit another task's goal, or write a reply while a conversation is being created on another Mac: it goes to a notice in the sidebar.
- **If you come from 0.4.35 or earlier:** Waiting for you is behind the bell at the left edge; a question leaves it once you have seen it, and those you opened before the update and have not answered are listed once more; Team mode and the daily analysis are out of the way unless you use them. Appearance has two switches: one for whether a question you have seen leaves, one for Team mode and the daily analysis. The [0.4.36 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.36-preview.1) say more.
- Known issues: if you rename a bot while the sidebar is hidden and the new name is refused, for example because it is too long, nothing says so and the old name comes back. A conversation you open can take the keyboard from a text box you went to while it was opening.
- A `shifu` command-line tool you installed separately (for example `~/.cargo/bin/shifu`) is not updated with the app: install it again from this release's package. One from 0.4.35 or 0.4.36 works as before, without this version's fixes. Once an older one has written to a conversation, a `shifu ask --you` question you have not answered there can be gone.
- **After you update from 0.4.34 or earlier:** if you use remote access, turn it off and on once under Remote Connection so that the new version takes over, and tick Start at login again if you use it. A question an agent asked with `shifu ask --you` before the update still goes when that agent's next turn begins, or when you open its conversation while that is asleep. If you skipped versions, the [notes of those in between](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md) say what else changed.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every macOS permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md). Since 0.4.19 an agent also needs your approval before it uses the computer, in a Shifu conversation for each task; coming from an older version, an agent that uses the `shifu computer` command in a conversation that stayed open through the update can ask for it only after that conversation is started again or resumed.

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.36 preview · December 24, 2026

- **Before you update from 0.4.34 or earlier: copy the computer-use screenshots you want to keep to a folder of your own, outside `~/.shifu`.** Since 0.4.35 Shifu deletes them after 7 days; before that it kept them forever. The first clean-up after the update permanently removes the screenshots in `~/.shifu/computer/screenshots/` that are older than 7 days, and renaming or editing one where it is does not reliably keep it. It runs when the background process of computer use starts, and once a day while that runs; the [0.4.35 notes](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1) say exactly which files it takes. If you already have 0.4.35, nothing changes.
- **Questions you have seen leave Waiting for you by themselves.** "Hide conversations I've read from Waiting for you" in Appearance is now on, unless you turned it off yourself; it used to be off. While it is on, a question no longer counts once you open its conversation: it leaves the Dock badge, ⌘J and the next daily notification at once, and the list as soon as your pointer and keyboard are out of it. A row with a reply you have begun stays. New: one that came while you were already in its conversation leaves too, once you have seen it and go on to another conversation. What you had no time to see stays: a question that was in front of you for less than 1.5 seconds at a stretch, because you left at once, the window was in the background, or a page such as Progress, a remote Mac or the Setup Checklist covered it. One you marked as unread or put aside with Not now does not count as seen. Approvals stay until you answer them or put them aside with Not now.
- With that switch on, questions you opened before this update and have not answered are listed once more, and leave when you open them: the older version could not tell whether you had seen them.
- **The sidebar starts with your projects.** Waiting for you is now behind a bell in the strip of icons at the left edge. The bell shows how many conversations wait for you, in amber when an approval is among them. Click it to see the list in place of the projects, and again to go back; nothing but your click changes which one shows.
- Progress, the project manager, the daily analysis and your bots are now icons in the same strip, there with the sidebar hidden too: hover for the name; all but Progress keep their right-click menu. To add a bot, click the animal at the top of the sidebar (My Bots).
- **Team mode and the daily analysis are out of the way unless you use them.** A new switch in Appearance, "Show Team mode and the daily analysis", brings back Team Mode… in the Shifu menu, the mode choices for tasks, and the daily analysis among the bots you can add. After the update it is on if a task is in Team mode, new tasks start in it, or the daily analysis is in My Bots (the last one only when you update from 0.4.16 or later); otherwise it is off. What is already on stays, works and can be turned off, and nothing is deleted. In 0.4.17–0.4.20 every task worked as a team; coming from one of those, tasks are Simple after the update, and Team mode comes back with this switch and then Turn On Team Mode in a task's menu.
- Fixed: a conversation you marked as unread while you were in it lost that mark when you marked another one too.
- Fixed: some clean-ups went by the beginning of a name, or took every old file, so something you had put in Shifu's folders yourself could go with them. In `~/.shifu/computer/backups/` that was every folder whose name begins with `app-update-`; in `~/.shifu/runtime/` everything whose name begins with `.tmp-` and every version of Node.js but the one in use, and when you removed Shifu's Node.js that one and `npm-global` as well, whole; in `~/.shifu/computer/actions/` every `.jsonl` file, and in its `shots` folder every file, that had not changed for 14 days; and in `~/.shifu/computer/grants/` `.json` files that are no permission, which were deleted or changed when computer use was stopped or permissions were withdrawn. Installing or updating the Computer Use helper or the browser tools also first cleared a folder that already had the name of Shifu's temporary one. Each of these now checks more before it deletes, and leaves what does not look like Shifu's own. So when you update or remove Shifu's own Node.js, the version that was in use stays on disk if anything in its folder was changed since, or if an earlier Shifu installed it. Removing it takes the agents installed with it (npm packages with a command) and leaves anything else in `npm-global`. Either way Shifu says what is left and where.
- Fixed: `shifu workspace create`, in a repository with `shifu.rules` set, and `shifu workspace merge` took a file they could not read as text for an empty one and wrote over it: `.git/info/exclude` and `CHANGELOG.md`. The first now only gets its lines added at the end; for the second the merge stops and says so, and also when it is a link. A note in `changelog.d` that is a link stays there; before, the text of the file it led to went into `CHANGELOG.md`. The merge also no longer writes over a file that git ignores: one in your main checkout stops it, one in the integration workspace makes it skip that branch, or stop when main itself has the file. And changes in the integration workspace that are not committed stay; before, a conflict or a failed check undid them. A branch that would write over one is skipped, and a failed check that leaves such changes in files of its branch stops the merge. It names the files each time. Git before 2.38 cannot tell beforehand, so with it the merge stops when that workspace holds any file that git ignores.
- Fixed: when Shifu added its hooks to Kimi's `config.toml`, it wrote the whole file anew, and your comments and layout were gone. Now it writes or changes only its own hooks. The file as it was before Shifu's first change is beside it, as `config.toml.before-shifu`, unless it was empty or not there yet.
- Fixed: a copy of a conversation's file that you kept in Shifu's `agents` folder under another name was taken for that conversation, so closing or resuming the copy closed or changed the conversation itself. It is now left alone, with a message.
- Fixed: when the file that holds computer use's Stop switch was damaged or gone, pressing Stop and then Resume could bring back a permission you had given before. It now ends every earlier one.
- Known issues: a question you marked as unread while you were in its conversation loses that mark when Shifu restarts, also for an update: stay on it for 1.5 seconds, go on to another conversation, and it leaves the list. When a Not now ends while the Mac is asleep, the bell may count that question only after some conversation changes or you come back to Shifu's window. If you rename a bot while the sidebar is hidden and the new name is refused, for example because it is too long, nothing says so and the old name comes back. When Claude asks you to choose something without a question mark at the end ("Choose a branch"), Shifu takes that for a finished reply, so it can leave the list before you have seen it.
- A `shifu` command-line tool you installed separately (for example `~/.cargo/bin/shifu`) is not updated with the app: install it again from this release's package. One from 0.4.35 works as before, without this version's fixes. Once an older one has written to a conversation, a `shifu ask --you` question you have not answered there can be gone.
- **After you update from 0.4.34 or earlier:** if you use remote access, turn it off and on once under Remote Connection so that the new version takes over, and tick Start at login again if you use it. A question an agent asked with `shifu ask --you` before the update still goes when that agent's next turn begins, or when you open its conversation while that is asleep. If you skipped versions, the [notes of those in between](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md) say what else changed.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every macOS permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md). Since 0.4.19 an agent also needs your approval before it uses the computer, in a Shifu conversation for each task; coming from an older version, an agent that uses the `shifu computer` command in a conversation that stayed open through the update can ask for it only after that conversation is started again or resumed.

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.35 preview · December 23, 2026

- **Before you update: screenshots taken for computer use are now deleted after 7 days; they used to be kept forever.** The first clean-up after the update permanently removes the screenshots in `~/.shifu/computer/screenshots/` that are older than 7 days. Copy any you want to keep to another folder first; renaming or editing one where it is does not reliably keep it. The clean-up runs when the background process of computer use starts, and once a day while that keeps running. It deletes only files that carry the kind of name Shifu gives a screenshot and were last changed within a second after the time in that name. Nothing is deleted while `SHIFU_COMPUTER_HOME` is set.
- **After you update: if you use remote access, turn it off and on once** under Remote Connection, so that the new version takes over, and tick Start at login again if you use it. This fixes conversations started on this Mac from another one (New in the remote window, or `shifu remote new`): they ended at once when no separate `shifu` was installed here, or an old one, and now start with the one inside Shifu.app.
- Fixed: dragging the window's edge could freeze Shifu for seconds and leave a blank strip beside the page, because every open conversation was drawn again at each step. The terminals now keep their size while you drag and take the new one once, when you let go or pause. A terminal behind another tab is no longer drawn at all, and shows its latest output the moment you open it. Measured in a test page with real terminals, not yet in the installed app: a drag of 120 steps with eight conversations sends 8 sizes instead of 880.
- A question an agent asks you with `shifu ask --you` now stays until you answer it, you write something in that conversation yourself, the agent takes it back or asks a newer one, or the conversation ends. Before, it vanished without a word when anything else began the agent's next turn, such as a background task that finished. While the agent works, the question still shows, and an answer given then is queued. While an approval or the agent's own menu is up, only that shows; the question, and an answer you had started, come back afterwards. This holds for Claude and Codex conversations, except when the agent's sandbox keeps Shifu from telling which conversation asks: such a question still goes with the next turn. With Kimi, Qwen and CodeBuddy a message from another conversation still ends the question, and with other agents the next turn does. Needs both the app and the `shifu` command-line tool updated; a question asked before the update still goes when the agent's next turn begins, or when you open its conversation while that is asleep.
- Waiting for you no longer greys out or moves down a question or an approval you have opened and not answered. If you would rather not see questions you have already opened, turn on "Hide conversations I've read from Waiting for you" in Appearance (off by default): a question then leaves the list, the Dock badge, ⌘J and the daily notification once you open its conversation, and comes back when that conversation asks something new. Its own row in the sidebar still shows that it waits for an answer, and approvals always stay.
- The Not now menu has **Done, let it rest** for a turn that is over and asks nothing. It ends that wait: the conversation leaves the list, the Dock badge and ⌘J, and `shifu status` lists it as idle. Nothing is sent to the agent, and its next turn shows as usual. A reply half typed in Waiting for you is no longer lost when its row would leave the list. Needs both the app and the `shifu` command-line tool updated.
- A Claude turn that stops on a usage limit, a sign-in problem or an overloaded server now shows in Waiting for you with the error as its text, and notifies you. Before, the conversation kept showing as running until you opened it. Needs Claude Code 2.1.78 or later, and works for conversations started or restarted after the update.
- Fixed: once Claude had compacted a conversation by itself while it was idle, that conversation did not go to sleep, and its one-tap replies and the buttons of a `shifu ask --you` question were gone, until it finished another turn. Needs both the app and the `shifu` command-line tool updated.
- Fixed: a click in the sidebar, on a tab, in the team bar, in Waiting for you or in the Computer Use panel sometimes did nothing and had to be made again. It was lost when the list was updated between press and release.
- The Computer Use button is always in the top-right corner, also with no task open and over the Progress page, and no longer goes away once you have answered the last request. Its panel also lists what you approved and denied, with the time, from the two most recent days in its record. A double click on Approve or Deny answers one request only, and the second click of a double click on Stop no longer resumes computer use.
- New command `shifu end <conversation>`: ends a conversation of the app and takes it off its task, so that an agent can close helpers it no longer needs. An agent can end only conversations in its own task; you can end any of them from a terminal of your own. It refuses, says why and changes nothing while the conversation works, waits for your approval or answer, holds a live computer-use approval, has unsent text in its own input box or a message that has not reached it yet, or has background work its agent reported. A reply you have begun in Shifu's window does not hold it back, and is kept. It also refuses an agent other than Claude or Codex that is still running, because Shifu cannot read its input box: end that one in the app. Having the conversation open does not hold it back. Transcripts and folders are never deleted. For a day, the name of an ended conversation is not given to a new one.
- New command `shifu task rename <task-id> <new-name>`: renames a task in the sidebar. Needs both the app and the `shifu` command-line tool updated.
- When an agent moves a conversation shown in another split to a different task (`shifu move`), the keyboard stays where it is.
- Fixed: a Check for Updates… that failed dropped the new version an earlier check had found.
- The window confirms terminal output about once a second, or every 64 KiB, instead of once for every piece of output. In a test page that only received output, 40 pieces a second with nothing drawn, the page's process used 1.5% of one core instead of 2.7%; the installed app has not been measured yet.
- Some items above need the `shifu` command-line tool updated too. The one inside Shifu.app is updated with the app. One you installed separately, such as `~/.cargo/bin/shifu`, is not: install it again from this release's package. Known issue: once an older one has written to a conversation, for example with `shifu tell`, that conversation's unanswered `shifu ask --you` question is gone.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.34 preview · December 22, 2026

- This release also brings what 0.4.33 would have: 0.4.33 was built but never published, so no one was offered it. Its two changes (the update card that appears at once with "Checking for updates…", and `shifu computer zoom --menubar` with its own permission) are described in the 0.4.33 section below and are part of this version. 0.4.32 is the last version anyone received before this one.
- Idle sleep is more careful. A Claude conversation that still has work coming is no longer put to sleep: when Claude reports at the end of a turn that background tasks are running (background commands, subagents, monitors) or that it has scheduled wakeups (`/loop`, `ScheduleWakeup`, `CronCreate`), the conversation stays awake. Before, sleep closed it and its wakeups and background tasks were lost. A conversation that holds a computer-use approval (approved, unexpired, not revoked) is not put to sleep either, because waking it is a relaunch and the approval ends with the earlier launch. When a conversation is relaunched anyway (a restart or a resume) while its approval still had time left, the agent is told the approval ended because the conversation was relaunched and that it should ask again, instead of the general "no valid grant". Needs both the app and the `shifu` command line updated.
- A conversation that idle sleep refused no longer stays awake for good: Shifu tries it again after an hour (and at once when the conversation changes, as before), so one whose computer-use approval has ended does go to sleep later. One kept awake for background work or wakeups can sleep again once Claude ends a turn with none left. Shifu keeps a short log of every sleep, wake and refusal with its reason in its own folder (`sleep.log`, the last 500 lines, never message text), and `shifu status` says under a conversation waiting on your reply why it was kept awake (`kept_awake` in `--json`). Needs both the app and the `shifu` command line updated.
- Shifu uses less CPU while agents work and while its window is shown. A tool call that changes nothing no longer rewrites the conversation's record or sends the whole conversation list to the window again. The Codex usage numbers are looked up at most every 15 seconds (was every 3) without checking each of Codex's compressed old transcripts; the numbers are the same and can arrive up to 15 seconds later. With the window open and nothing changing, the conversation watcher no longer starts tmux, rereads every record and rescans the inboxes of ended conversations every half second; status changes and message delivery still show within half a second, and only a terminal title that changes while nothing else does can take up to 2 seconds to reach the sidebar. Outside full screen the window is no longer checked seven times a second for full screen, but when it changes size and every 2 seconds besides. The memory line's count every 5 seconds reads the system's process table inside the app and asks tmux once, instead of starting `ps`, `pgrep` and three `tmux` commands each time; it refreshes as often as before and shows the same figures. The real CPU saving in the running app has not been measured yet. The record, list and Codex usage changes need both the app and the `shifu` command line updated; the rest need only the app.
- An agent asking for computer use can wait for the answer in one call: `shifu computer request … --wait` asks as before, then waits for you to approve or deny it in the Shifu desktop app. An approval returns the grant, a denial returns `grant_denied`; it waits up to 30 minutes by default (`--timeout` changes that, at most 24h) and then returns `grant_wait_timeout` with the request still open (a request itself lasts 24 hours; one that has lapsed returns `grant_request_expired`). If you press Stop, a waiting request returns `computer_stopped` at once, and asking with `--wait` while stopped is refused before any card is filed; both tell the agent to ask again only once you resume computer use. Without `--wait` nothing changes.
- Computer Use says what happened in three places. On a locked screen, reads and actions return `screen_locked` at once (nothing was read or sent; wait for the person to unlock) instead of `window_not_found`; a refused action, foreground read or menu bar capture shows in the desktop app's Computer Use panel as refused, and `shifu computer doctor` reports whether the screen is locked. A real locked screen has not been tried yet. `shifu computer <subcommand> --help` (or `-h`) prints that subcommand's usage with no permission needed and nothing started (`resume` and `perform-secondary-action` show the general help). The action log keeps the helper's reason next to "unverified" (such as `suspected_noop`, `synthetic_input` or `value_mismatch`), still never the text typed or the values read back.
- An agent that asked you something with `shifu ask --you` can take the question back: `shifu ask --you --withdraw <id> [reason]`. Only the conversation that asked can withdraw it, and not once it is answered; this works from a Shifu terminal conversation too (an agent started there by hand). A withdrawn question leaves Waiting for you and `shifu status`; `shifu record` and the task record show it as withdrawn, with the reason; a later `shifu reply` to that id says it was withdrawn and sends nothing. Known issue: if the question is withdrawn outside a turn (after a silent stop), the row can keep showing it with its quick-reply buttons until a new turn starts. Needs both the app and the `shifu` command line updated: with an older command line, `--withdraw` asks a new question instead.
- Run `shifu move --task <ID>` in a My Bots conversation, with no name, to move its live tab to a regular task. The conversation keeps running, the bot stays pinned and its other conversations stay put.
- Known issue: after updating from 0.4.32, a Computer Use helper still running from before does not know menu bar permissions until you run `shifu computer stop` or it has been idle for 5 minutes. Nothing is captured in the meantime.
- Known issue: a Claude conversation that was already waiting when you update is kept awake for its background tasks and scheduled wakeups only from its next turn on; until then idle sleep can still close it as before.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.33 preview · December 20, 2026

- Clicking the update icon in the left toolbar (when there is no update card yet) or Shifu → Check for Updates… now shows the update card at once, reading "Checking for updates…", instead of waiting for the update feed to answer. The card can be minimized and reopened while the check runs, and clicking again does not start another check. The result then fills the same card: the new release, "up to date", or the error with Try Again. A feed that gives no answer within 30 seconds counts as an error, so the card never stays on "Checking for updates…" (only the check has this limit, not a download). A card minimized meanwhile stays minimized, and a download in progress is never replaced. The automatic check after launch stays quiet as before.
- Agents can now look at the menu bar. `shifu computer zoom --menubar [--display ID]` captures only the menu bar strip at the top of one display (the main one by default): whatever is on screen inside it, including the clock, notification indicators, other apps' menu bar icons, and the top edge of any window that reaches into it; nothing below the strip, and never the whole display. It needs its own permission: the agent asks with `shifu computer request --menubar --reason …`, the approval card in Shifu says plainly what the strip shows, and a grant without it gets `grant_scope` (no grant at all gets `grant_required`). A capture that fails or comes back blank is refused instead of returned as an empty image, and every look is written to the action log. Apps Computer Use leaves out of every capture (password managers, Shifu itself) have their own windows left out, but an icon of theirs that another process draws (recent macOS hosts many in Control Center) can still show. On a real screen (macOS 27.3, one display) it captured the status icons, the clock and the app menus; a notch, an auto-hidden menu bar and a second display have not been checked yet. Needs both the app and the `shifu` command line updated.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.32 preview · December 18, 2026

- After switching to another task and back, or restarting Shifu, a file you open from a conversation joins the preview group already open beside it, instead of splitting the conversation again and halving its height. A preview group left open by 0.4.31 or earlier is not recognized; close it once after updating.
- Clicking in the sidebar no longer scrolls it away. Click a row in Waiting for you or its Open, or a task or conversation row: the conversation still opens on the right and its task is still marked current, but the sidebar stays where you were instead of gliding to that task's row. A switch from outside the sidebar (⌘J, a notification, a conversation opened from search) still brings the row into view, unless you scrolled the sidebar in the last two seconds.
- Each title in Waiting for you now has the first line to itself: the agent's mark and the age move to the line below, just before Not now, so a sidebar at its default width shows about 30 letters of a title instead of about 18, and no row gets taller. Where moving them would add a line to the row (buttons that already fill the line), or on a row without Not now, they stay beside the title as before.
- A single click on a file title Codex hasn't recorded yet, in a Codex reply while Codex is still writing it (a long reply reaches Codex's record only seconds after its title appears) no longer goes to Codex, which opened the file in its own reader. Shifu's menu says "Codex is still writing this reply" and turns into the file menu at the same place once the reply is recorded; a title that turns out to link to a web page gets Open Link, and if Shifu still can't tell which file it is after the reply ends, the menu says so. Scrolling, typing or a click elsewhere while it waits cancels the click, and the click is never passed to Codex later (the scrolling or typing itself still reaches Codex as usual). Holding the button down, dragging or double-clicking on a title still goes to Codex, as before.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.31 preview · December 18, 2026

- Pending sign-offs are hidden by default, including after a restart. Turn on “Show sign-offs in the sidebar” in Appearance to see them. Approvals and questions stay visible.
- "Waiting for you" is easier to read and use. **Not now** moves off the title's line to the end of the line with the answer buttons and Reply…, so a row's title is no longer cut to about ten letters; the title still shares its line with the agent's mark and the age. Picking "In an hour" right after opening Not now in a scrolled sidebar is no longer refused as "The list just changed"; when a pick is refused, the menu closes so the message can be seen. When shown (Appearance → Show sign-offs in the sidebar), tasks awaiting your sign-off take one line each (two in a narrow sidebar; task, who signed and what they checked, age, Open), newest first, with only the newest three shown until **Show all**; the sign command is shown once above them, and hovering a row shows that task's own command. After you answer a question with a button, the other options and the Other… field are plainly greyed out and your choice is ticked; if sending fails they are offered again.
- Shifu recognizes bold, italic and inline-code file titles in Codex replies. The file menu lets you choose another app, and previews open beside the conversation when space allows.
- A click on a file title in a Codex reply, made as the reply appears and before Codex has recorded it, now waits up to 0.3 seconds for Codex to record the reply, and if it does, Shifu's file menu opens as usual. When Codex records it later than that, as it does while it is still writing a long reply, the click still goes to Codex, which opens the file in its own reader (#494). A click on a title followed at once by a click elsewhere (the sidebar, another tab) no longer goes to Codex either, and no menu opens over where you went; after a click on other underlined text, the keyboard is no longer pulled back into the conversation.
- `shifu sign help` (and a sign-off whose whole text is the one word help or usage) now prints usage instead of recording a sign-off that says "help"; `shifu sign -h` and `--help` print usage as before.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.30 preview · December 16, 2026

- "Waiting for you" rows have **Not now**: put a wait aside for an hour, until this evening (18:00) or until tomorrow morning (09:00). It leaves the list, the Dock badge and ⌘J until then and comes back as not opened; a new wait from the same conversation shows at once. The snooze is kept in Shifu's home, so `shifu status` lists it under "Snoozed" and `shifu jump` skips it. Tasks awaiting your sign-off are listed read-only at the end of "Waiting for you": **Open** shows the task, and you still sign in your own terminal with `shifu sign --master`.
- Once a day at 09:00 (or the first time Shifu is running after 09:00 that day), one notification: "N waits over a day old", counting the waits in "Waiting for you" that began more than 24 hours ago; snoozed waits and tasks awaiting your sign-off are not counted, and with none there is no notification. Clicking it opens the oldest wait, as ⌘J would. The day it went out is kept in Shifu's home, so a restart or a second window does not send it again that day. The first notification for each wait is unchanged.
- A Codex question asked with `shifu ask --you` can be answered again when Codex ends its turn right after asking, without a closing message. `shifu reply` and the app's answer buttons used to refuse it with `stale_wait`; the turn now waits on that question. This fixes the known issue listed in 0.4.29.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.29 preview · December 16, 2026

- Waiting for you shows "Yes, go ahead" and "Continue" on a finished Claude or Codex turn: one tap answers that turn only, and if a new turn has started nothing is sent and the row says so. "No…" and "Stop…" open the reply box with the start filled in and send once you add a reason.
- Waiting for you and the Answer drawer show a question an agent asked you with `shifu ask --you`: one button per option (up to four; long labels are cut, whole on hover), an "Other…" field and "Open". A tap answers that question only; if it was already answered or the turn changed, nothing is sent, the row says so, and it stays on the list. Only Claude and Codex questions get buttons (Codex: see the known issue below); others show the question and "Open".
- A one-tap answer only goes to the conversation that was under the pointer when you pressed. If the Waiting for you list moved under the pointer as you pressed, or just before, nothing is sent and the row says "The list just changed. Nothing was sent."; once the list is still, tap again. Space or Enter on a focused button still answers the question that button showed when the key went down. The Answer drawer now also closes by itself after you answer a multiple-choice question with a number key or Space, as it already did after Enter; numbers and spaces typed into the question's own answer field do not count.
- New tasks start with Reports back off; turn it on per task from the team bar. Tasks made before keep their setting. While it is off, a conversation that joins a task is no longer announced to the lead, so the lead does not hand it work nobody asked for, and the notes the lead and its teammates get at start follow the switch.
- A conversation opened with Answer in the drawer closes the drawer by itself only after you answered it there: a question by sending your answer with Enter, an approval by its key or a click. A draft typed and erased, or Back to latest, is no answer; an option or Other above the drawer, or a one-tap reply in Waiting for you on the same wait, is one. A report arriving while you type in Other leaves the drawer, the draft and the keyboard where they are. A message Shifu delivered to the conversation (a lead's `shifu tell`, another conversation's report) used to close the drawer too, sending the view and the keyboard back to the lead.
- Known issue (#459): a question a Codex conversation asks with `shifu ask --you` can currently not be answered through Shifu (`shifu reply` and the buttons refuse it as out of date). Type the answer into the Codex conversation. Claude questions are not affected.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.28 preview · December 16, 2026

- Agents can record a closed question for you with `shifu ask --you --option Yes --option No <question>`, then end their turn; `shifu status` shows the question and options. Answer Claude or Codex with `shifu reply <id> <answer>`: the first answer wins, with the current wait checked before delivery. A changed wait cancels delivery; you can answer again only while the original question is still pending. Sleeping conversations are woken first. Answer other agent kinds in their original terminal. An agent in a Shifu conversation cannot answer for you; `shifu record` shows "asked you" and "you answered". Claude, Codex and Kimi startup notes explain how to ask.
- Type a short reply to Claude or Codex in Waiting for you. Shifu stops if the turn or conversation changes and avoids sending the same reply twice. Open the conversation for permissions and multiple-choice questions.
- Click × on a conversation tab to end the conversation or hide its tab and keep it running. You have five seconds to undo an end request.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.27 preview · December 15, 2026

- With No confirmation (full access), new and resumed Codex conversations no longer show "Hooks need review" for Shifu's status hooks, including after Shifu moves or its hook command changes: Shifu tells Codex, for that conversation only, that those seven hooks are trusted, and writes nothing to Codex's config. Your own and a project's hooks still ask for review; with Agent's own settings nothing changes.
- The first-run guide's project list now also offers the folders Claude Code and Codex recorded working in (such as projects under ~/Desktop/Workspace), most recently used first; only paths and times are read from those records. Ones in Desktop, Documents or Downloads are listed as recorded and marked "used in Claude Code", without looking inside, so macOS does not ask; they are checked after the Search Desktop tap.
- `shifu status` now gives each conversation waiting on you the kind of wait (approval, question tool, a reply that asks, a finished reply) and an id: a new wait always gets a new id, even within the same second, and a reused conversation name never repeats an old one's. `shifu status --json` also carries the latest sign-off state of each conversation's task. This is the first step of the one-tap decision queue: later buttons use the id to answer only the wait that is still on screen. Nothing changes in the window.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.26 preview · December 14, 2026

- Dropping a file over 100 MB (a 224 MB recording, say) into a chat now pastes its real path instead of just reporting the limit; the file is not copied or uploaded, and the sidebar footer says so. If the path cannot be found, the message tells you to select the file in Finder, press Option-Command-C to copy its path, and paste it. Files up to 100 MB are still copied as before.
- While dictation or an input method is still composing, the interim text wraps inside the terminal from the cursor's column instead of running past the right edge, and stays in sight on the bottom row. Committed text and ordinary typing are unchanged.
- The "since you looked" counts slow down far less as tasks are added: with 80 tasks and 24,000 inbox files, one count went from about 35 s to about 0.7 s, and the numbers shown are the same as before.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.25 preview · December 14, 2026

- Choose Check Folder Access in the Shifu menu to test Desktop, Documents or Downloads from the app and terminal server without interrupting chats.
- Right-click a Claude Code chat to remember or forget folders it may read. New and resumed chats in that working directory use the rules without changing write or command approvals.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.24 preview · December 13, 2026

- Waiting for you: a conversation waiting for your approval or asking you a question no longer disappears once you open it. It stays in its group, dimmed and after the ones you have not opened, until you approve or answer; a finished reply that asks nothing still leaves when opened. ⌘J goes to the next row after the one in front, unopened ones first, wrapping at the end, and the Dock badge always counts the same rows as the list, dimmed ones included. The menu item is now called Jump to Next Waiting Agent. A question already waiting the first time Shifu starts counts as not yet seen, so it is not dimmed. Needs only the app updated.
- With the sidebar hidden, the sidebar button on the left rail shows a small count of the conversations waiting for you, the same number as the Dock badge; nothing waiting shows nothing. The button's tooltip says it too, e.g. "Show Sidebar — 3 waiting for you".
- The sidebar brings the current task into view. When you switch tasks from the sidebar, ⌘J, a notification, the `shifu` CLI or search, its row glides in if it was out of sight; it stays put when the row is already visible, on ordinary refreshes, and for two seconds after you scroll the sidebar yourself. Task names are no longer cut first: the right side of the first line keeps only the age ("7m"), and the state moves to the start of the second line ("Running · Login bug"), so even the narrowest sidebar shows a few words instead of "U…". The second line leaves out the conversation's title when it nearly repeats the task name. Needs only the app updated.
- The × on a conversation's tab now collapses the tab in one click: the conversation keeps running, and Undo in the corner brings the tab back. It no longer opens a menu holding a red End. To end a conversation, right-click its tab or its sidebar row and choose End. The hint on an exited conversation now says what works: click it to resume, or use Resume or Retry on the bar above its terminal (the right-click "Resume Conversation" it named does not exist). Needs only the app updated.
- Agents can find their sidebar task, create a task under a chosen folder, and start or move conversations independently of the working directory.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.23 preview · December 12, 2026

- A conversation's right-click menu (on its tab and its sidebar row) has Restart: one click ends the conversation's agent process and brings back the same conversation in the same tab, with its name, task, place and lead unchanged. After updating Claude, Codex or Shifu, it gets the conversation running the newly installed version without ending and resuming it by hand. Offered only for a conversation its saved session id brings back exactly (Claude, Codex and others); one that is still working takes a second click to confirm. Unsent text in its input box is lost. An exited or asleep conversation still resumes when you open it. Needs the app updated.
- A bot in My Bots has Rename on its right-click menu: rename it right in the sidebar, Enter to confirm and Esc to cancel, as for a conversation. Its role and look stay as they are, and the name is still 1–24 characters. The Project Manager and Daily Analysis keep their names, which follow the app's language. Needs the app updated.
- Coming back after a while shows what happened in each task: a task row in the sidebar counts what its record got since you last looked at it, and opening the task (or coming back to the Shifu window) lists the newest few under the team bar, with send-backs, reports and sign-offs first; Record shows all of it, × closes the line. A task seen for the first time starts with nothing new.
- Opening an image link from a conversation (PNG, JPG, GIF, WebP, SVG) shows the image beside that conversation, which stays in view: to its right when wide enough, below it when narrow, as a tab only when small. Only that conversation gives up room; the others keep their widths, and closing the image gives the room back. Later images open in the same image area.
- The sidebar now follows changes made to the task list outside the app (another Shifu command, or a conversation editing the task file) within half a second. Before, it kept showing the old tasks until Shifu was restarted.
- Fixes: in a Team task, Answer on a conversation that asked a question or finished with a reply opened it in the drawer, which closed by itself about three seconds later; it now stays open until your answer sends the conversation back to work. The Remote Mac popover (status bar → Remote) and the host settings popover open whole above the status bar, where they used to open as a strip about 30 px tall at the bottom of the window.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.22 preview · December 9, 2026

- Less than half the size. The app is 28.8 MB installed instead of 68.4 MB; the download is 21.8 MB instead of 49.4 MB, and an update from inside the app downloads 15.5 MB instead of 42.9 MB. These were measured on a build of this version before it was signed, so the published package can differ slightly. The next two items are where it comes from.
- Smaller portraits. The 288 painted cat portraits are now lossy WebP, stored at the largest size they are ever drawn (Retina 2×, sidebar text at 150%): 4.5 MB instead of 29.3 MB, and they look the same. Needs only the app updated.
- Smaller programs. The app, the remote relay and the `shifu` CLI are now built without symbol tables and with whole-program link-time optimization. Measured on their own: the app's program 52.4 → 42.0 MB, the relay 7.4 → 4.1 MB, the CLI 4.4 → 3.2 MB. The portraits above live inside the app's program, and these figures leave that change out. Nothing else changes.
- Less CPU while Shifu is in the background. While its window can still be seen but another app or window has the keyboard, the header cat and the running rings hold still on their current frame and go on when the window comes back to the front. The amber approval pulse and the Computer Use orb keep moving, so you can still notice them from another app. While the window is hidden (fully covered, minimized, on another Space, or the app hidden), everything stops, as before. The approval pulse is now drawn by the compositor: it looks the same, but while a conversation waits for your approval it no longer makes the window restyle 60 times a second. Needs only the app updated.
- Fewer processes in the background. The branch beside each folder in the sidebar is read straight from the repository's `.git/HEAD` instead of running `git` for every folder every 5 seconds: with 20 conversations in 8 folders, that is 96 fewer `git` processes a minute. Only unusual repository layouts still ask git. The branch shown is the same as before, with one exception: in a repository whose config holds a value git rejects, git failed and the sidebar showed no branch; it now shows the branch HEAD names. Needs only the app updated.
- Usage limits are checked less often while the window is hidden (fully covered, minimized, on another Space, or the app hidden). Each installed CLI is then asked for its limits every 30 minutes instead of every 5. Kimi stays at 5 minutes: its login goes stale soon after Kimi Code stops, and a missed check could not be made up. The other things only the window shows are read less often too: the usage Shifu reads from local files (such as Codex sessions, Qwen and CodeBuddy), the full-screen state and the computer-use record. A window that is only partly behind other windows counts as shown and keeps the usual pace: each CLI every 5 minutes, every minute while Shifu is in front. When the window shows again, all of this is read again at once. The CLIs are the exception: they are asked again at once if the last check is more than 5 minutes old, or more than a minute old when the window comes back in front with the keyboard; until new numbers arrive, numbers older than 10 minutes are marked stale, as before. Needs-you notifications, messages and reports between conversations, and the computer-use Stop switch are as quick as before. Needs only the app updated.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.21 preview · December 8, 2026

- Two modes: Simple and Team. After this update every task is in Simple mode, as before 0.4.17: no lead, no team bar, no automatic reports back, every conversation of a task opens as a tab, tasks no longer fold to one line in the sidebar, and conversations are not told at start who leads. `shifu tell`, `ask`, `read` and `status` still work by hand. Team mode is what 0.4.17 introduced: a lead the others report to, a team bar, results that come back by themselves, and teammates in a drawer beside the lead. The first time you open Shifu after updating, a "New: Team mode" card appears in the bottom right (it does not take focus). It lists your tasks of several conversations first, each with its lead as before; "Turn On Team Mode" brings them back, or tick "All tasks, and new tasks from now on". To turn it on later, right-click a task and choose "Turn On Team Mode", or use Shifu → Team Mode…; "Mode (new tasks)" in the New Task window sets the mode later tasks start in. Leads and orders are still stored and come back as they were. The Project Manager, Daily Analysis and My Bots always stay in Simple mode. A Team task's menu has "Choose Lead…". On a new install the first screen offers Simple or Team (Simple preselected), and with Team the agent you pick is the lead. Needs both the app and the `shifu` CLI updated.
- The team bar no longer repeats the tabs. A conversation of the task that has a tab is switched to on its tab; the team bar lists only the conversations without one, the lead first. Each conversation has one place in the window, so the two rows can no longer disagree on order. The lead's tab is marked "Lead", a conversation waiting for your approval or answer has its name in bold, and a tab's tooltip gives its state and for how long. Resting the pointer on a tab behind another (or reaching it with the arrow keys) shows its latest output, as a team-bar chip does. Clicking a tab, the one in front included, does what clicking its chip did: the keyboard goes to its terminal, an open drawer closes, and what it waited for leaves Waiting for you. Reports back and Only the lead stay in the team bar. Needs only the app updated.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.20 preview · December 8, 2026

- The sidebar's right edge is easier to drag. Over the line between the sidebar and the terminals the pointer turns into a left-right arrow, and a thin line lights up after a moment. Dragging it changes the width pixel by pixel, still between 180 and 520 pixels, and the width is kept when you let go: Shifu → Appearance… shows the dragged value under Sidebar Width, and its − / + move 20 pixels from there. Double-click the line for the default width. While you drag, the terminals keep their size and lay out once when you let go, so Claude and Codex do not redraw all through the drag. The line works from the keyboard too: Tab to it, then ← / → change the width by 20 pixels, and Home and End go to the narrowest and widest. There is no line while the sidebar is hidden. Needs only the app updated.
- The computer use guide (docs/COMPUTER-USE.md) is now in English.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.19 preview · December 7, 2026

- Computer use now works per task grant, a breaking change: an agent without a grant cannot even list apps, window titles or screenshots; every read and action returns `grant_required` (only `guide`, `capabilities`, `doctor`, `stop-all`, `resume`, `request` and `revoke` remain). The agent first runs `shifu computer request --app <bundle-id>[,…] --reason <why> [--foreground] [--for 2h]` and tells you it is waiting; you see a card in the Computer Use… panel of the Shifu desktop app (which conversation, which apps, foreground or not, how long, why) and approve or deny it. Once approved it can read and operate only those apps, and the foreground only if it asked for it; the grant ends when it expires (2 hours by default, at most 24), with `shifu computer revoke`, or with Stop, and after Resume the agent asks again. Display screenshots and display zoom are on now, showing only the granted apps' windows. Needs the app, the `shifu` CLI and the Shifu Computer Use helper all updated.
- `shifu computer permissions` now asks macOS to confirm the owner (Touch ID or password) before opening the permission window; run from an agent conversation it is refused before any dialog. The readiness panel's button still works and shows the same confirmation first.
- A grant is bound to the launch token Shifu gives an agent when it starts it, not to the conversation's name: another process using the same name gets nothing. Conversations started before this version get a token on their next start or resume; until then asking returns `grant_needs_launch_token`. A grant holds only in the task it was approved in, and a conversation moved to another task asks again; when which task it is in cannot be told, requests are refused (`task_unknown`). The conversation, title and task on a card come from what Shifu noted when it launched the agent, so same-named conversations of the terminal workbench and the desktop app never get mixed up.
- Computer use MCP tools need the grant too, `get_desktop_state` and `zoom` included; display screenshots are on with it, showing only the granted apps' windows. An MCP client Shifu did not start asks for its connection with the new `request_access` tool; its card says so, the grant is not tied to a task, and once approved that same connection can use it.
- Copy, cut and paste shortcuts (Cmd+C/X/V) wait for you to be idle like `paste-text` does, and are not sent when `computer_foreground` is `never`.
- Computer use can see the whole desktop: `shifu computer get-desktop-state` lists the displays, the frontmost app and the on-screen windows of each display (app, window ID, title, frame); windows of password managers and of Shifu Computer Use itself are left out. Display screenshots include only the windows listed as allowed at that moment, and with per-task grants (above) only the granted apps' windows.
- Zoom in on what is too small to read: `shifu computer zoom` crops a region of a window at native resolution. `get-app-state --element-frames` gives each element's box in the screenshot's pixels, so finding an element by pixel needs no scale arithmetic.
- Acting on screenshot coordinates is safer: every screenshot carries a `captureId`. With `--capture-id`, a coordinate click, scroll or drag is not sent if the window moved or a new window (sheet, dialog, popover, including an excluded app the image does not show) now covers the point; it returns `stale_capture`, and you observe again. An ID is good for one action within 60 seconds. A drag whose destination changes on the way is released where it is and reported with an unknown effect, never dragged back. `--capture-id` is for background actions only and is refused with `--restore-window`. Element-index clicks, scrolls and drags that fall back to pixels get the same check, against the read you received (after a `--wait-for`, read again first). Needs both the `shifu` CLI and the Shifu Computer Use helper updated; an older helper gets `feature_unsupported` and the request is not sent.
- Computer use has an MCP entry: `shifu computer mcp` offers reading windows, clicking, typing, scrolling, dragging and the other operations as MCP tools, so agents that can only use MCP tools can use them too (Claude Code: `claude mcp add shifu-computer -- shifu computer mcp`; for Codex see docs/COMPUTER-USE.md). Screenshots come back as images, so the model no longer has to open a file to see them; the rules for not interrupting you and `background_only` work exactly as on the command line. Each connection has its own session, so two clients reading the same window never use each other's element indexes; an action by element index carries the ID of the snapshot the index was read from (`snapshot_id`, or `--snapshot-id` on the command line), and the action tools need the helper from this version.
- The MCP entry to computer use can now see the whole desktop and zoom in: `get_desktop_state` lists displays, the frontmost app and on-screen windows (display screenshots need a grant), `zoom` crops part of a window at native resolution and returns it as an image whose `captureId` works with a coordinate click, and window reads and actions take `element_frames` for each element's box in the screenshot's pixels.
- When a queued action is refused because you pressed Stop and then Resume, the action record now names that action (a click, for example), not a window read; typing by element index after reading the window by its ID and then naming it by position no longer reports that the element changed.
- Computer Use has a stop switch: `shifu computer stop-all` (or the desktop app writing the same switch) stops every agent from changing the screen or taking the foreground at once, while background reads keep working; a request still waiting for the person to be idle is cancelled too, and page-by-page scrolls and drags stop between steps and let go of the mouse button. Only the person resumes: `shifu computer resume` asks macOS to confirm the owner and is refused inside an agent conversation. Every request that changes the screen, and every refusal, is recorded in `~/.shifu/computer/actions/` (who, which task, which app, what was done, and the before/after screenshots the caller already received), never the text typed, and deleted after 14 days. System password and consent prompts, System Settings, any password field and any sign-in window with a password field no longer take agent input (signing in is the person's), and synthetic typing stops when Accessibility cannot say which field has focus; and Shifu's own windows can be neither operated nor read or captured; Keychain Access and the Passwords app are refused entirely like other password managers. (Reinstall the helper.)
- The desktop app now shows what agents do on this Mac, and stops them with one click. While a conversation of the task on screen acts on the computer, a small glowing orb with a few drifting motes appears in the team bar, with the conversation's name and the app. It opens a panel (also from Shifu → Computer Use… and the task's menu) with the record by conversation: each step, its result (a refused one says why in words), and screenshots from before and after. A large Stop computer use button and the global hotkey ⌃⌥⌘. stop every agent's computer use at once (the agents keep running) and withdraw every permission given; a Stop that could not take effect turns the chip red and says why (the hotkey also sends a system notification); only the person resumes, from the panel, and each task then asks again. The panel also turns the on-screen agent cursor off. No motes when the system asks for reduced motion.
- Computer use can show the agent cursor on screen (off by default): turn on "Show the agent cursor on screen" in the desktop app's Computer Use panel, and each action's point lights up with a soft blue ring that glides from the last one, with a small spark burst on a click, gone within a second. It is drawn on a transparent panel that ignores the mouse and never takes focus; it never moves the real pointer and never appears in the screenshots agents receive. With Reduce Motion on, only the ring shows. A `control.json` without `overlay` now means off. Needs the Shifu Computer Use helper updated.
- Computer Use pauses while the person types: an agent action that would change the screen of the app the person is typing in (it is in front and a key was pressed in the last 3 seconds) waits until they stop, then is sent once; if they keep typing it gives up with `user_active` (`foregroundGate.reason: "typing"`) and the attempt is recorded in the action record. If they start typing again just before the action is dispatched, it is refused outright and never resent; the agent observes again. Actions on other apps, and reads, are not affected. (Reinstall the helper.)
- Small Computer Use fixes: a refused display zoom is now recorded in the action record; the display index in the action record and a window's display are right on vertically stacked displays (a window spanning two goes with the one it covers most); foreground typing checks again, after reading the focused field, that the target window and that same field still have focus and, last, that the target app is still in front, so no further characters go out if the person switches apps or focus moves to a password field meanwhile; a guarded background click whose target window closes after the capture check answers `stale_capture` (observe again) instead of suggesting the foreground; and the guide now says an element-index drag with `--restore-window` is refused before anything is raised (`pixel_fallback_needs_background`). (Reinstall the helper.)
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.18 preview · December 7, 2026

- One window per task: a task with several conversations opens on its lead's tab alone (saved layouts stay as they are). Clicking another conversation of the task (in the team bar, the sidebar or Waiting for you) opens it in a drawer on the right of the lead's window: its real terminal, so you approve or answer right there. "Open as tab" turns it into a tab, and a conversation that already has a tab still opens in it. When another conversation waits for your approval or answer, a line under the team bar says who and what; Answer opens the drawer, which closes by itself once answered. Opening a task lands on its lead instead of jumping to the one that waits. Needs only the app updated.
- Reports back: when one conversation hands another work with shifu tell, the other's closing message goes back to it by itself once that work is done, so you are not the messenger between them. A turn you start yourself, a shifu ask (which has shifu reply) and a report itself never trigger a report. The task's record shows it as "reported"; the team bar's "Reports back" switch turns it off for a task.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.17 preview · December 6, 2026

- One door per task: in a task with several conversations, the first one is its lead (right-click another conversation or its tab and choose Make Lead, or drag it to the top), tagged "Lead". Such a task folds to one line in the sidebar by default: what the lead is doing, and how many of the others need you, are working or are done. Clicking the task opens the lead, or first a conversation that needs you. `shifu status` marks the lead, each conversation is told at start who leads its task, and the lead hears when a conversation joins.
- See through the glass: a task with several conversations gets a small bar over its tabs, one name per conversation, the lead first, each with its status dot; one that needs you is in bold. Rest the pointer on a name to see the last lines it showed (read-only, refreshed while open) without opening a tab for it; click a name to bring its tab to the front. "Only the lead" closes the task's other tabs while those conversations keep running, and one Undo brings them all back.
- Task record: the record button on a task's row, or Show Record on its right-click menu, lists newest first what the task's conversations told, asked and answered each other and what they signed off. `shifu record [task]` prints the same in a terminal. It reads what Shifu already keeps and stores nothing new; from now on a message between conversations says who sent it, even without `--from`.
- Save memory: a conversation that finished a turn and waits on your reply is closed by Shifu once it has waited longer than the set time (4 hours by default; Never / 1 / 4 / 24 hours in Process Monitor), and shows as Asleep. Opening it, or a `shifu tell` / `shifu ask` from another conversation, brings back the same conversation by its session id, and the message arrives once it is ready. One with a program still running under it or unsent text in its input box stays awake. While the window is hidden or minimized, Shifu's own refreshes and spinners pause and its process check slows to once a minute.
- Messages between conversations arrive, and you can see when they do not. With colour off in the terminal (a tmux started with `NO_COLOR`, for example), any link on screen made Claude's suggested next message read as a draft you typed, and a message to that conversation waited until its next turn; that is fixed. A message queued for over a minute shows as an envelope mark on the recipient's sidebar row; hover it for how many wait, for how long and why. `shifu tell` names the reason when it could not deliver. `shifu ask` now also reaches Antigravity, Kimi and other conversations. A message for a terminal that is scrolled back waits until it is back at the latest output.
- Clicking an exited conversation's tab at the top resumes it, as clicking its name in the sidebar does; choosing the tab from the keyboard counts too. Restoring the layout after a restart, switching tasks or a tab coming to the front on its own still resumes nothing.
- The window no longer jumps around when you act faster than conversations start and saves finish: pressing ⌘T twice opens and keeps both tabs, picking another task while a new one is starting leaves you where you clicked, a late reply no longer makes a task you just started vanish from the sidebar, and Shifu reopens on the task you looked at last.
- File links in agent replies: a local file link that a Codex reply shows as its title alone opens Shifu's file menu also when the click comes right as the pointer arrives, as the reply ends, or when the title wraps at the pane's edge; such clicks used to open the file in Codex's own reader inside the terminal. A file link with a line number in a Codex reply (such as `main.rs:42`) can now be clicked, and a wrapped path keeps its link across the indentation of the next line. If a file linked in a Codex conversation disappears, Shifu reports that it cannot find the file and leaves the conversation visible.
- Safer previews: a local web page previewed in a tab can use only the files in its own folder plus public https resources; it can no longer send requests to any server, reach services on this Mac or your network over http, or submit a form elsewhere. Open pages that fetch live data in your default browser. A single file a page loads in one piece may be at most 64 MB (video and audio are not affected), at most 128 previews are open at once, and a Markdown preview says when images were left out for that reason. A `%` in an image or link file name no longer leaves a Markdown preview blank.
- Conversation search (⌘K) now finds Kimi Code conversations. Large transcripts are read line by line, so the first search no longer takes a hundred MB of memory at once, and folder links that point back at each other inside `~/.codex/sessions` no longer hang the lookup.
- Setup: Shifu's own Node.js repairs itself when a version's folder in `~/.shifu/runtime` is incomplete, where every attempt used to download everything and then fail; `NODE_OPTIONS` from your terminal and `~/.curlrc` no longer affect the install. The Setup Checklist and the Welcome Guide no longer leave a dead "Back to Setup" button or a row stuck on "In progress…" when closed while an Install or Sign In tab is still opening, and the menu brings a hidden one back.
- `shifu sign` keeps working after a conversation is moved to another page with `shifu act right`, `below` or `own`. A master sign-off (`shifu sign --master`) brings up the macOS authentication dialog only when you type it in a terminal of your own; from a Shifu conversation or with no terminal it is refused with no dialog.
- Also: Process Monitor shows CPU use under system languages that write decimals with a comma (German, French), and reading the process list and the Setup Checklist's checks now have time limits; the new-session menu and sidebar show the official MiniMax Code icon; Autopilot hands its judge the real transcript path and still reports a timeout when the timed-out process has just exited.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.16 preview · December 2, 2026

- New users start in their own workspace. My Bots starts empty: add Project Manager and Daily Analysis from "Add or Remove Bots", and their folders are made only when they are opened. Anyone who used Shifu before keeps what they had. New Task and the + on a project row no longer list or preselect the Project Manager's, Daily Analysis's or a bot's own folder; New Task keeps the project you are in when it is your own, otherwise picks your most recent project, or asks you to choose one. Opening the Project Manager no longer hides the first-run guide, and Help → Welcome Guide opens it again at any time. The terminal task that installing an agent opens no longer counts as your project, and Sign In from the Setup Checklist opens in the task where you clicked it.
- Reopening a conversation brings back its own history. One that was never given anything (including after tmux or the Mac restarted, or when the agent only reported its startup) starts fresh instead of picking up another conversation in the same folder. A prompt or session id that arrives while it is being resumed is kept, and a fresh start forgets the previous session's id. Retry after a failed resume resumes the same conversation again, and if tmux could not start it, the original session id and any later update are kept. A session chosen in the agent's own resume menu (Pi's and StepFun's `/resume` included) and closed before a new message reopens to that session; this relies on the agent reporting which session was picked, which opencode does not do. Conversations recorded before this update resume as they did before.
- Close idle conversations to free memory: the process monitor can close conversations that finished a turn and are waiting on your reply (after a second click to confirm; never on its own). Only conversations with a saved session id are listed; they show as Exited, and opening one reopens exactly that conversation by its id. They are closed one at a time, each checked again right before: any that changed, started working, asked you a question or was opened on screen (split panes too) meanwhile is skipped and named. Conversations waiting for an approval or an answer, working ones, and records from before this update (until their next turn finishes) are never listed. A Codex conversation whose transcript cannot be read with certainty (a question not yet confirmed as shown, an unreadable result, a file still being written) is left open.
- Opening a Running task shows a working conversation, even if its tab was put away or a file was open last; this includes the pinned Project Manager and Daily Analysis rows. A turn that finishes while the desktop is starting now clears the Running mark.
- See what Shifu adds, and who signed off: the read-only `shifu added` lists generated hook files, Shifu's hooks in agent settings, default launch commands and startup notes (`--context` for the full static notes, `--json` for structured output). Task members record what they checked, their verdict and the commit with `shifu sign`; `shifu signs` shows the history and `shifu status` the latest sign-off. A conversation's sign-off is recorded only when Shifu can verify it belongs to the task; a master sign-off (`shifu sign --master --task …`) asks macOS to authenticate you. The history is a local file that your own account can edit. `shifu status` also explains why a queued message has waited over a minute, and its JSON report includes the queue length, the oldest message's time and the last delivery check.
- Local HTML links in Codex replies offer a playable page in the conversation's tab group even when the link title contains inline code. Clicking the link again after viewing source returns to the page.
- Project Manager and Daily Analysis instructions follow the desktop language, and role files you edited are kept. Daily Analysis in English accepts English requests and the existing Chinese scheduled prompts. On GitHub, the agent integration guide (`docs/AGENTS.md`) is now in English, with the Chinese edition at `docs/AGENTS.zh-CN.md`.
- Reliability: inbox scans skip hidden files, so macOS AppleDouble (`._*`) sidecars no longer interrupt delivery of queued messages. Autopilot reports `stopped` only after it has written its final event, so callers can safely clean up the run directory. When a Codex transcript was replaced by another file of the same length, search and the open-question hint could keep reading the old one and miss a new question; a replaced file is now read again from the start.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.15 preview · December 1, 2026

- Agents install without Node.js: on a Mac without Node, one click on Install for Codex, Gemini CLI, Qwen Code, CodeBuddy, opencode or Pi first downloads the official Node.js LTS from nodejs.org (checksum verified) into `~/.shifu/runtime`, then installs the agent with it. No admin password, and nothing changes in the system, Homebrew or your npm config; a Node or agent you installed yourself still comes first. StepFun gains an Install button too. The Setup Checklist shows the version with Update and Remove, and the CLI has `shifu node install|update|remove|status`.
- Pick the language yourself: Shifu → Language and the Appearance panel offer Follow the Mac / English / 中文, one choice for the window, menus, notifications, the `shifu` CLI, the guidance new conversations get and the remote gateway. The window, menus and notifications switch when Shifu restarts (the panel offers it; agent conversations keep running); a running remote gateway switches when it restarts.
- Memory you can see: each conversation's memory (with the node, MCP servers and browsers it started) shows in the process monitor, on hover in the sidebar and in `shifu status` (`memory` in `--json`). When the Mac's memory gets tight, the figure at the lower right changes colour, and before macOS's own "out of application memory" dialog Shifu sends one notification naming the three biggest conversations; clicking it opens the process monitor.
- A simpler first screen: only the most recently changed project is ticked (it was five), so Start opens one task with one agent instead of repeating each agent's first-run setup five times. It says when no project was found or the search stopped early, what to do next, and why Start is greyed out; the folder search button names every folder it opens.
- The `shifu` CLI speaks the Mac's language even before the app has been opened (from the terminal's locale, then the Mac's preferred language). `shifu new <agent>` checks the agent's command first: if it is missing, it says which command and how to install it instead of opening a conversation that exits at once. `shifu status` also lists the terminal workbench's conversations, and the `shifu agents` table follows the language.
- On GitHub, the README, install guide and remote-relay guide now open in English (Chinese in `README.zh-CN.md`, `docs/INSTALL.zh-CN.md` and `docs/REMOTE-RELAY.zh-CN.md`). The website still serves Chinese at `/` and English at `/en/`; both, like the README and install guide, have a four-step quick start.
- On file systems with coarse timestamps, a message queued right after an inbox scan is picked up on the next poll instead of waiting for the one-minute recheck.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.14 preview · December 1, 2026

0.4.13 was not published on its own, so this version includes all of it too (more of the CLI in English, long queued messages saved to a file, `shifu remote` using the app's own gateway; details under 0.4.13).

- Two things to know first: `shifu web` task pages can no longer open local or internal addresses (loopback, private ranges, cloud metadata and the like; redirects, in-page requests and names that resolve inward are blocked too). To open a local page on purpose, name the allowed host or host:port when starting `shifu web serve`, with `SHIFU_WEB_ALLOW_LOCAL` or `--allow-local` ([example](WEB-POOL.md#本机与内网地址)); both are read only when the service starts, so passing the flag to `open` or setting the variable after the service started does not change a running service. And a damaged, unreadable or unknown permissions setting now starts agents with their own approval prompts instead of skipping them.
- `shifu remote` follows the language too: its help, messages and errors, and what it tells the management page, the phone page and the app, use the language chosen in Shifu's settings (`language` in settings.json), else the Mac language the app recorded, so an English Mac no longer gets Chinese; data such as `--json` is unchanged. A running remote gateway keeps the language it started with until it restarts. `shifu remote link` shows the management page's actual port. `shifu` run from an ordinary terminal (no `SHIFU_HOME`) with no language chosen also follows the Mac language the app recorded.
- Remote connections hold up better: one stalled viewer no longer holds up the others on the same Mac, a Mac back from sleep or a network change reconnects at once, and a dropped viewer frees its slot right away; `shifu remote serve` and the relay exit cleanly on SIGTERM.
- A smoother app: a terminal flooding output no longer grows memory or stalls the window; starting conversations, reading large files and plan limits run in the background; a child process that times out is killed and reaped instead of hanging or leaving zombies.
- Safer files: the editor refuses to save through a `.md` symlink whose target is not Markdown (a link to another Markdown file still writes to its target); within one running Shifu, of two edits made from the same original only one saves and the other reports the file changed (two separate Shifu processes can both report success); a temp file left by a crash no longer makes saves fail; dropped files are capped at 100 MB; conversation records, settings and configs are written whole.
- Safer page previews: an HTML file opened in Shifu still runs its own scripts and styles, but can no longer read other files on the Mac or reach the Shifu window; pages whose scripts load data files from their folder may not fully work, so open those with the default app. Background terminals can no longer overwrite the clipboard through OSC 52.
- Folder or conversation names with quotes, `$` or `;` no longer break out of commands; conversation names are checked one way everywhere, and two conversations in folders whose names differ only by `.` and `_` no longer share a tmux session. These two need the app and the CLI updated together: if you installed `shifu` for the terminal, replace it with the one in the new package.
- `shifu ask` no longer reads a half-written answer or loses one that arrives right around its timeout. The `shifu web` task pool no longer overbooks concurrent opens, a stuck page fails in time, and a dropped browser connection is retried.
- Lid-closed mode's one-time permission hands its admin script straight to the macOS prompt instead of a file that could be changed first. The in-app update feed can no longer be moved back to an older release.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.13 preview · November 30, 2026

- On a Mac set to English, more of the CLI is English: `shifu help`, and the usage, errors and agent guides of `new`, `act` and the terminal workbench (sidebar, menus, tabs), `find`, `computer`, `browser`, `web` (its web task pool answers each request in its caller's language) and `workspace`. `shifu remote` is English too from 0.4.14 on. Text Shifu matches on screen or the app reads back stays as it is.
- A long message queued for a conversation is saved to a file, and only a one-line pointer to it goes into the input box. That line now stays short in both languages, and a very long message id gets a short file name that never replaces another message's.
- `shifu remote …` uses the remote gateway the app carries (and its web pages), with no install from source; a `shifu` reached through a link still finds its app.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.12 preview · November 30, 2026

- A conversation an agent starts with `shifu new` inside Shifu now gets its own session, like one made in the app, so the app opens it. It used to land in the terminal workbench's window, where the app failed with "can't find session" and the conversation looked stuck; agent conversations left there are moved back when opened. Old plain terminal tabs in the workbench (the system's own shell) carry no identity Shifu can read, so they are not moved; the message says how to keep using them in the workbench.
- When a conversation can't be opened, the message names it and says what to do, in the menu language; several errors each get their own notice, closable one by one, instead of replacing one another.
- The left sidebar can be resized: drag its right edge, and the width is remembered; double-click the edge for the default. In a narrow window it gives the terminal splits the room they need. Appearance… has Sidebar Width, and sidebar text size also has Option-Cmd-= / - / 0 (in the View menu).
- On a Mac set to English, the Shifu CLI and what it tells agents are English too: the note new conversations get, the output of `shifu status`, `tell`, `ask`, `reply` and `read`, and the relay prefix. `"language": "en"` or `"zh"` in settings.json sets it by hand.
- A Codex conversation that was just opened and never prompted (the new welcome screen from Codex 0.171) shows as idle and receives `shifu tell`, `shifu ask` and its first queued message.
- After tmux restarts, a new conversation no longer picks up an old conversation's pane record; when Shifu cannot confirm a pane's state during Close, it keeps the record and reports the error.
- The desktop can dismiss exited conversations left in the old terminal workbench, and Close protects the running conversation when two records point to the same pane.
- Starting several Claude conversations at once occasionally failed one of them ("claude-hooks.json is not valid JSON"); fixed.
- When a remote Mac is saved on two relays, the CLI lists both relay addresses and saved names so you can pick the connection by name.
- 0.4.4 and later can update to this version from inside the app. From 0.4.7 on the signature is the same and every permission is kept; coming from 0.4.4–0.4.6, turn Accessibility and Screen Recording back on for the Computer Use helper in System Settings → Privacy & Security, and macOS may ask again for folders such as Desktop. If the prompts keep coming, see [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.11 preview · November 30, 2026

- A narrow toolbar on the window's far left holds the sidebar toggle, conversation search and updates; it stays when the conversation list is collapsed.
- The update card opens next to the toolbar's update icon and can be minimized at any time: on a new-version notice, during a download and on the up-to-date message. The download keeps going; clicking the update icon shows the same card with live progress, and a failed install still offers Retry.
- Picking one of Claude's long-context models (such as Opus 1M) when starting a conversation no longer fails with `model "opus[1m]" is not a model id`.
- Conversation records are more reliable: a single failed tmux query no longer marks running conversations as exited, and two conversations started at once no longer take the same name.
- You can update directly from 0.4.4 or later inside the app. macOS permissions carry over from 0.4.7 and later. When updating from 0.4.4–0.4.6, macOS may ask you to grant folder access, Accessibility, and Screen Recording again. See [macOS permissions across updates](MACOS-PERMISSIONS.md).

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.10 preview · November 30, 2026

- While an update downloads, the card can be put away: "Later" becomes "Hide", and the download keeps going. The update icon at the lower right stays blue; clicking it (or Check for Updates… in the menu) shows the progress again.
- 0.4.4 and later can update to this version from inside the app; it shares the signature used since 0.4.7, so every permission is kept.

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.9 preview · November 30, 2026

- An update icon now sits at the window's lower right: click it to check for updates. When a new version is waiting it turns blue with a small dot, and after "Later" closes the card, clicking the icon brings it back.
- The sidebar notice after a signing change now uses the ordinary text colour with its buttons on their own row, so it no longer looks like an error.
- 0.4.4 and later can update to this version from inside the app; it shares the 0.4.7 and 0.4.8 signature, so every permission is kept.

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.8 preview · November 30, 2026

- After an update that changes the signing certificate, programs the old build left running no longer keep macOS asking for Desktop access. On launch Shifu stops the browser helpers and the Computer Use helper the old build left behind and restarts the remote server. If chats still run under the old build, the sidebar says how many and offers "Restart chats" (work in progress stops; each chat comes back when you open it) or "Not now". On the first launch of this version the old signature is unknown, so Shifu only shows the notice and stops nothing; later updates with the same certificate change nothing.
- 0.4.7 and this version share a signature, so every permission is kept. Coming from 0.4.6 or earlier, see the 0.4.7 notes.
- 0.4.4 and later can update to this version from inside the app.

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.7 preview · November 29, 2026

- Notarized by Apple: Downloads are now signed with Apple's Developer ID and notarized by Apple: on first open macOS only asks whether to open Shifu, with no trip to Privacy & Security. Because the signature changes once, upgrading from 0.4.6 or earlier makes macOS treat the Computer Use helper as a new app: the new version says so once when it first opens; turn Accessibility and Screen Recording back on for Shifu Computer Use in System Settings → Privacy & Security (remove the old entry with − first); macOS may also ask again before Shifu reads folders such as Desktop or Documents. This happens only once; later releases keep the same signature and the permissions. In-app updates work as before. If macOS keeps asking about Desktop or other folders after you click Allow, background programs started by the old version are still running with the old signature: quit Shifu and restart your Mac once, and chats pick up their saved sessions when you click them (see [macOS permissions across updates](MACOS-PERMISSIONS.md)).
- Opening a file no app claims (such as .csr, .pem or .log) now opens text files in the default text editor and shows other files in Finder, instead of an error.
- 0.4.4 and later can update to this version from inside the app.

Built by GitHub from the public source, signed with Apple's Developer ID and notarized by Apple; see BUILD-INFO.json in the package.

## 0.4.6 preview · November 28, 2026

- On an English Mac the whole window is in English: sidebar, statuses, tabs, right-click menus, terminal panels, usage, notifications and the update card. Chinese Macs are unchanged.
- Release notes in the update card show as paragraphs and lists.
- One-click agent installs are more reliable: when npm's global folder isn't writable (Node from the nodejs.org installer), agents go into `~/.npm-global` with no admin password; opencode, Factory Droid and Crush get their real program with newer npm; a failed install says "Install didn't finish — see the tab" and offers Install again instead of staying on "In progress…".
- 0.4.4 and later can update to this version from inside the app.

Built by GitHub from the public source, signed with Shifu's own fixed certificate, not notarized; see BUILD-INFO.json in the package.

## 0.4.5 preview · November 28, 2026

Works out of the box on a new Mac:

- No need to install tmux first: Shifu.app carries its own and uses it when none is installed; people with their own tmux keep using it.
- Missing an agent? Click Install: its official installer runs in a Shifu terminal tab, and the agent appears in the list when it's done. Agents that need Node.js say so first; Claude Code needs no Node and is listed first. Agents that aren't signed in get Sign In.
- The Setup Checklist gains Browser use, Computer use and Notifications rows, one button each.
- `shifu browser` sets up its runtime on first use (needs Node.js 20+), and `shifu computer` installs the helper Shifu.app carries on first use, then you grant its permissions; neither needs the Shifu source anymore.
- 0.4.4 can update to this version from inside the app (Shifu → Check for Updates…).

Built by GitHub from the public source, signed with Shifu's own fixed certificate, not notarized; see BUILD-INFO.json in the package.

## 0.4.4 preview · November 28, 2026

The download now includes the changes since 0.4.3, with a matching app, CLI and optional Computer Use helper:

- In-app updates: from this version on, Shifu updates itself. Use Shifu → Check for Updates…, or let it check quietly once a day after opening; when there is a new version, a card in the bottom-right corner offers Update and Restart, which downloads it, checks its signature, replaces the app and opens it again while agent conversations keep running in tmux. The CLI inside the app and an installed Computer Use helper come along. 0.4.3 and earlier need one last manual download.
- The app alone is enough: it carries its matching CLI, so conversation status, notifications and the project manager no longer need a separate `shifu` install. Install the CLI only to use `shifu` in a terminal.
- First run is one screen: it finds the agents on this Mac and the projects in your usual code folders; tick them and press Start to get one task per project with the first conversation open. Missing tmux or agents are listed with their install commands, and Shifu → Setup Checklist… shows them again later. Fixed a dead end where a new install could not choose a folder or create a task; the empty page has Add Project. The first-run screen, the new-task form and the empty page are in English on an English Mac.
- Permissions: a fresh install asks once before the first conversation (on the first-run screen, the No confirmation switch), with Agent's own settings preselected; upgrades keep their setting. Antigravity tool calls are approved automatically only when Shifu started it in no-confirmation mode.
- More agents: Aider, Goose, Amp, Cursor CLI, Factory Droid, GitHub Copilot CLI and Crush appear in the new-conversation list when installed (the sidebar shows only that they are running). Add your own CLIs in `~/.shifu/app/agents.json`; `shifu agents` lists where each agent was found, whether it is signed in and how it reports status. Fixed picking an agent in the new-task dropdown.
- When an agent ends within seconds of starting (not installed, not signed in, Node.js too old), its panel explains why, with the install or sign-in command to copy and the last lines of output; Retry starts it again the same way.
- Waiting for you is ordered by urgency: approvals, then questions, then finished results, each row with one line saying what it needs, such as the command it wants to run. Sub-agent approvals are no longer missed, and ⌘J and `shifu jump` go to the most urgent one first.
- File › Open File… (⌘O) opens any file in Shifu. Word preview adds DOC, RTF and ODT; files Shifu cannot show offer to open in their default app.
- Sidebar: a newly chosen folder shows up right away; drop a conversation on a folder without tasks to start a task there, and the × next to it removes it from the sidebar (files on disk stay). My Bots can add animal companions or pick one at random. The usage panel shows only installed CLIs and folds away those without numbers; Claude quota prefers the scheduled check.
- Browser and Computer Use stay out of your way: `shifu browser open` no longer shows a window by default (add `--show` to watch); `shifu computer` waits for you to pause (up to 90 seconds) before a foreground or clipboard step and then restores your app, window and pointer; it can type into a chosen text field and read it back. `shifu web` no longer types into a control that changed after a page reload.
- A Codex reply title naming several files also lists files whose paths contain encoded non-ASCII names.
- 0.4.3 and earlier packages remain available.

Built by GitHub Actions from the public source; signed with Shifu's own fixed certificate and not notarized. The build source is recorded in BUILD-INFO.json inside the package. Upgrading from 0.4.1 or later keeps the Computer Use permissions.

## 0.4.3 preview · November 23, 2026

The download now includes the changes since 0.4.2, with a matching app, CLI and optional Computer Use helper:

- Conversations can ask each other: `shifu ask <conversation> <question>` waits for `shifu reply` (100 s by default; a late answer is queued into the asking conversation with its question). `shifu tell` to a Claude or Codex conversation uses the same checked queue: it waits for an empty input box and never overwrites a draft. Long or multi-line messages are saved to a file and the input box gets one line with its path, so they no longer stick there.
- New agents: opencode and Pi are first-class, with running, waiting-for-approval, asking and finished shown in the sidebar. Gemini CLI appears in the new-conversation list when installed (no status yet).
- The sidebar conversation menu now matches the tab's, with rename in the sidebar. 用回话题名 and 消息送达状态 are gone from the menus; `shifu inbox` still shows receipts.
- New task: the project picker is a dropdown, with paths for same-named folders, and the create button stays visible in short windows.
- Terminal: a Codex reply title that names several files opens a Shifu file menu instead of failing in Codex's viewer; fixed rows drawn twice after quick window resizes.
- Queued messages reach Claude conversations running with colour turned off (NO_COLOR) instead of mistaking Claude's suggestion for a draft.
- With lid-closed running on battery, an attached external screen is woken again.
- `shifu new --help` and similar commands print usage instead of opening an empty task named help; an Antigravity conversation shows 复制会话 ID before its first message, with the reason it is not available yet.
- 0.4.2 and earlier packages remain available.

Built by GitHub Actions from the public source; signed with Shifu's own fixed certificate and not notarized. The build source is recorded in BUILD-INFO.json inside the package. Upgrading from 0.4.1 or 0.4.2 keeps the Computer Use permissions.

## 0.4.2 preview · November 22, 2026

The download now includes the changes since 0.4.1, with a matching app, CLI and optional Computer Use helper:

- After a restart, a conversation comes back when you open it: Shifu no longer relaunches every conversation at startup. The one you open (including 项目经理 and 每日分析) resumes its own session; the rest show 已退出, with 恢复会话 on hover and in the right-click menu.
- Waiting for you: opening one conversation in a group no longer clears another conversation's row; only the one that stays in front for a moment counts as seen. The right-click menu gains 标为未读 (a seen reply turns bold and returns to the list) and 置顶 (the task stays first in its project). The tab menu drops 移到下面 and 移到右边; drag the tab instead.
- New conversations: the agent type is a dropdown listing only the agents installed on this Mac (found on your terminal's PATH, including nvm, volta and bun installs); a missing one links to its install page. New tasks offer a permission choice: no approvals (the default) or each agent's own settings.
- Usage: the bottom-left shows a countdown to the next quota reset in whole days and hours, such as 6d6h; expanded, each window's reset sits under the week and 5h columns.
- Appearance: terminal text 10–24 pt and sidebar 80%–150%, with ⌘= ⌘- ⌘0 for the terminal. The menu bar follows the system language.
- Codex: background memory consolidation no longer marks the conversation exited, and Word and other file links keep opening from Shifu; file titles and wrapped paths open in full screen and split panes.
- New `shifu find` command: from a description such as "the screenshot I sent you" or "files I got on WeChat this week", it lists candidates from files dropped into Shifu, images pasted into Codex, WeChat downloads, Downloads and Spotlight.
- Computer Use reads hidden and minimized windows, keeps window indexes per app, and checks new windows and controls after actions.
- Fixed a conversation showing up in two tasks.
- 0.4.1 and earlier packages remain available.

Built by GitHub Actions from the public source; signed with Shifu's own fixed certificate and not notarized. The build source is recorded in BUILD-INFO.json inside the package. Upgrading from 0.4.1 keeps the Computer Use permissions.

## 0.4.1 preview · November 21, 2026

- Computer Use permissions survive upgrades: from this release on every download is signed with the same Shifu certificate, so macOS sees the same app and the Accessibility and Screen Recording access you gave Shifu Computer Use stays on after later upgrades. Moving from 0.4.0 or earlier to this release needs one last re-grant. The certificate is Shifu's own, not issued by Apple, so macOS still warns on first launch.
- Click a .docx path in a conversation and choose "Preview in Shifu" to read its text and tables in a tab; "Open with default app" remains for editing.
- 0.4.0 and earlier packages remain available.

Built by GitHub Actions from the public source; signed with Shifu's own fixed certificate and not notarized. The build source is recorded in BUILD-INFO.json inside the package.

## 0.4.0 preview · November 21, 2026

The download now includes the changes since 0.3.9, with a matching app, CLI and optional Computer Use helper:

- Waiting for you: the sidebar says what each conversation is waiting for and skips citations, links and paths; it tells examples apart from questions that really await your answer; local questions awaiting a reply show with a question mark. Opening one moves it out of the reminder area, and a new question that comes later reminds you again. Opening one conversation no longer clears the others' notifications. A single-conversation task shows both the task name and the conversation title.
- Many conversations: while one conversation is delivering a message, the other terminals keep accepting input. Right-click a Claude or Codex tab to see the delivery status of its last 30 queued messages and withdraw ones not yet sent; queued messages reach Claude and Codex again.
- After a restart: conversations come back on their own after the Mac restarts, started a little apart; one that quit with an error is tried again; long-running conversations can be picked up again, and background supervision checks their results.
- Progress page: one line per task, and tasks without a goal fold into one line; hand a checklist line to one of the task's conversations; a task's conversations share notes; saving no longer overwrites what a conversation changed meanwhile. Each conversation is told at every start which task it belongs to and where the goal file is; when its work does not fit the goal it follows what you asked and tells you.
- Terminal: a scroll bar on the right of each conversation; in Codex, "back to latest" works after selecting older text and appears once the terminal is connected. Document links, filenames with spaces, broken-up paths and paths in Chinese brackets in Codex terminals open; Office files open in their own app.
- Window: a hanging git no longer freezes the window; edited role instructions are kept; a notice appears when the app and CLI do not match.
- Parallel workspaces: `shifu workspace list` shows each workspace's goal and marks the unregistered ones; a squash-merged branch counts as finished.
- The Computer Use helper is now started by macOS itself, so the permission you turn on for Shifu Computer Use in System Settings is the one that applies. Grant it again once after upgrading from an older package.
- The app, CLI and source now all carry version 0.4.0.
- 0.3.9 and earlier packages remain available.

Built by GitHub Actions from the public source; ad-hoc signed and not notarized. The build source is recorded in BUILD-INFO.json inside the package.

## 0.3.9 preview · November 19, 2026

The download now includes the changes since 0.3.8, with a matching app, CLI and optional Computer Use helper:

- The progress page is one card per task, showing its end goal, current focus and checklist progress. Write it on the card or have one conversation draft it; "tell this task's conversations" sends them the file's location, and conversations added to the task later are told on their own. GOALS.md checklists in project folders are listed separately.
- Sidebar: click a multi-conversation task's row to fold or unfold its conversations; drag the conversations inside a task up or down to reorder them, and the order is kept.
- In full screen the menu bar and title bar strip no longer cover the sidebar head and tab bars, and the window buttons no longer disappear.
- The [architecture notes](ARCHITECTURE.md) (Chinese) now cover queued input and per-task goals.
- 0.3.8 and earlier packages remain available.

Built by GitHub Actions from the public source; ad-hoc signed and not notarized. The build source is recorded in BUILD-INFO.json inside the package.

## 0.3.8 preview · November 18, 2026

The download now includes every change since 0.3.7, with a matching app, CLI and optional Computer Use helper:

- Interface: near-black default theme with more legible secondary text; in light themes the Codex composer is white with dark text. A task's "+" opens a plain terminal.
- Sidebar: drag to reorder project folders and the tasks inside a project; expand or collapse a task's conversations.
- Usage: the bottom-left footer rotates through each quota every four seconds; the expanded panel shows Codex credits, and the Qwen Token Plan quota is included.
- Terminal file links open for encoded Chinese paths, Markdown file labels and long multi-line paths.
- New `shifu web` page pool, `shifu remote` command line and MCP, filtered background window reads, and parallel agent workspaces with a single merge step.
- 0.3.7 and earlier packages remain available.

The `shifu web` runtime ships next to the CLI in `bin/web` and is copied with it (see the install guide in the package).

Built by GitHub Actions from the public source; ad-hoc signed and not notarized. The build source is recorded in BUILD-INFO.json inside the package.

## November 18, 2026

- Background window reads can be filtered by control type, by an element's subtree or by its ancestors, returning only the part needed, so long windows read faster and use less context. See the [computer-use guide](COMPUTER-USE.md). Source update; downloads not rebuilt.

- The sidebar usage footer now includes Qwen: the 30-day percentage used of the Bailian Token Plan (read-only through the installed `bl` client), with today's Qwen Code tokens on hover; the last numbers stay when the quota cannot be read. Source update; downloads not rebuilt.

- New `shifu web`: several agents can research at once, each in its own headless page. How many run together is set from free memory and CPU cores; extra tasks queue, and agents release their own task when done. Slow pages and pages whose head resources stall can still be read. See the [web task pool guide](WEB-POOL.md) (Chinese). Source only; download packages were not rebuilt.

## 0.3.7 preview · November 17, 2026

- Public downloads now include PR #25: queued input for existing conversations and batch/receipt-based outcome, verification and stall indicators, with matching app, CLI and script.
- Native-background guidance and strict-mode limits remain unchanged. The 0.3.6 package remains available. See [configuration and usage](AUTOPILOT.md#english).

## November 17, 2026

- The Apple Silicon 0.3.6 preview updates the matching app, CLI and optional Computer Use helper, including merged terminal responsiveness, task progress and session-status changes.
- New Claude, Codex and Kimi sessions receive an explicit native-background capability summary. The guide explains screenshot-only use and the conservative strict-mode limits.

- Current source adds durable queued input for existing Codex/Claude conversations, preserving drafts, approvals and unknown-send boundaries; terminal writes and native acceptance are separate receipts.
- Optional receipt-based batch outcomes appear under the existing Task, with invalid-proof and stall prompts returned to the original controller for adjustment. Running state and completion claims do not satisfy the target. [Configuration](AUTOPILOT.md#english). Matching app/CLI updates are required; existing downloads and local installations are not automatically replaced.

- Added Qwen Code / Bailian Token Plan with model selection, exact-session resume and status hooks. Credentials may come from the environment, a user-managed local file or a compatible vault. [Setup](QWEN.md#english).
- Added the existing local `shifu workspace` handoff commands and `shifu resume` for exited sessions. Step 5 Preview uses a 500000-token context; both Flash models retain 128000 and output limits remain 8192. These are source updates; existing release packages are unchanged.
- Daily analysis can send the first prompt to a fresh Codex session at its ready welcome composer. An optional scheduler catches up missing dated reports, waits for busy agents, and bounds retries when no report is produced. Login, folder trust, and approvals remain manual. [Setup](DAILY-ANALYSIS.md#english). Source update; existing release packages are unchanged.
- Terminal file links recognize URI-encoded names, Markdown and OSC 8 file labels, spaces and brackets inside quoted or Markdown destinations, and long wrapped paths. File labels use the existing viewer, default-app and Finder menu; web links still open once. This is a source update, not a new download package.

## November 16, 2026

- Raised the Step 5 Preview context window to 500,000 tokens while keeping both Flash models at 128,000. Update the CLI and reload the session to apply it; existing download packages do not update with source changes.
- Added an optional [Chrome bridge](CHROME-BRIDGE.md) with one-time enablement, up to three exact task bindings, background native forms and approved file inputs, page-preserving release and global pause. Existing desktop downloads are unchanged.
- Added StepFun Step Plan model/session entry and exact-session resume; Node/Pi and key setup are required separately.
- Bounded follow-up reports completion/blockers to the original controller, preserving human takeover and unknown-send stops; read-only artifacts and media metadata are supported.
- Remote tasks group sessions and preserve keyboard focus/collapsed state during refresh; remote session creation remains available.
- Managed builds use 8 GiB/3-day defaults and reclaim other inactive caches after failures. The new Apple Silicon preview includes matching app/CLI and the autopilot script; it is not notarized.

## November 15, 2026

Current source adds a pinned daily-analysis session for project progress and blockers. Security, cloud spend and agent usage reports require user-configured sources; scheduling is configured separately. Remote sessions support search, agent status and minimizing without disconnecting. Terminal links avoid duplicate opens from one click. Optional strict background computer use allows reads and accessibility text assignment, rejecting clicks, keystrokes and foreground fallbacks. Existing preview downloads do not include these source updates.

- Added source-only [bounded background follow-up](AUTOPILOT.md#english) for one or two existing Codex sessions, with reviewed goals, authorization and a deadline. Start detached, inspect read-only status or stop the controller. New replies reuse complete unchanged artifacts and expose file I/O/cache metrics. Human takeover and uncertain sends remain halted. No new desktop button; existing preview downloads do not include the script.
- Closed-lid operation responds to power-setting changes and restores its active hold if another power manager clears it. Explicit stop, expiry, thermal and low-battery protection retain priority. Transient reads are retried once; persistent failures still pause safely and keep the latest reason. Failed holds can be retried from the cup menu. See the [power guide](STEAMCUP.md). This source update is not included in existing preview downloads.

## 2026-11-14

- Added `shifu browser` using the pinned official Playwright CLI for DOM snapshots, element references, frames, tabs, screenshots and persistent isolated browser profiles. Existing Chrome requires explicit CDP/extension attachment approved by the user. Added installation scripts and `doctor` commands for native Computer Use and the browser runtime. [Browser guide](BROWSER-USE.md).
- Restoring a task removes and persists stale tabs whose agents have moved to another task, fixing cases where two sidebar sessions had three tabs. Pending joins are checked against current ownership so an interrupted later move cannot restore an obsolete tab. New layouts record agent ownership to preserve intentional cross-task views. Cross-task tabs in older layouts without ownership records need to be reopened once.
- Added an Apple Silicon remote preview package with the app, matching CLI and bilingual setup instructions; no Rust/Node compilation is needed on the user Mac.
- Local Shifu connects to another Mac through your own HTTPS relay. After remote approval, enter existing agent terminals or create a Claude/Codex session in a registered remote project. Connections can be saved and devices revoked; reconnection does not automatically replay input.
- Includes the candidate's closed-lid preferences and sidebar quotas; the meal-ordering bridge has been removed. Not notarized. Target-machine first launch, real agents, cross-country networking, native Chinese input and iPhone still need testing. [Setup and limits](REMOTE-RELAY.md).

## November 13, 2026

- Updated the app icon to the corner-joint mark: two interlocking geometric pieces in white on a dark background.

## November 12, 2026

- Edit and save Markdown in file tabs, with Cmd+S, draft recovery and conflict detection. Drag a tab into the outer third of the content area to split it.
- Closing a tab always offers to hide it while the agent keeps running, or end it. Agents viewed across tasks keep their original task membership.
- The cup menu adds timers and closed-lid operation, with low-battery and thermal pauses and recovery after an unexpected app exit. See the [power guide](STEAMCUP.md).
- An optional local service lets a phone view and reply to existing desktop terminals, with Chinese input and reconnection. Remote access requires a private network you configure. See [setup](REMOTE.md).
- `shifu computer guide` documents the shared computer-use entry point. Window selection, native file pickers and focus checks are improved; action readbacks can return changed controls while preserving receipts when the outcome is uncertain. Background operation can still trigger an application's own dialogs.
- Create and restore Antigravity conversations with locally available models and thinking levels. A meal-ordering button can connect to an existing local service; that service and its accounts are not included.

## November 11, 2026

- Computer use now recognizes standalone input windows, activates the selected window by ID or index, and restores the previous focused window after a temporary foreground read. An opt-in Finder/Safari task check is included.

- Antigravity quota monitoring uses the signed-in `agy` CLI (1.1.11+) and its [official `/usage` report](https://antigravity.google/docs/cli/commands/usage/). The footer shows used weekly and five-hour quotas for Gemini and Claude/GPT separately, with reset times and a five-minute refresh interval. Failed refreshes are marked stale or unavailable; Shifu does not store account credentials.

- Independent macOS computer use through `shifu computer`: inspect windows, capture screenshots, click, type, scroll and drag without running Orca. Grant permissions to Shifu's own helper; see the [setup and command guide](COMPUTER-USE.md).
- Filter controls by text, limit output, wait for visible text, and check file path conditions. An explicit foreground fallback briefly reads the window and restores the previous app. A changed control value does not prove that a file operation completed.
- Choose an agent for the project manager, inspect conversation status and relay messages through local commands. Search active conversations, hide the sidebar and split panes vertically.
- A bottom bar shows usage and process memory, with controls to keep the system or display awake. File tabs support HTML and audio/video previews.

Finder standalone rename editors can now be observed, edited and committed; verify the resulting file paths. Background browser reads may return only toolbars; wait for specific body text. There is no browser DOM channel yet.

## 中文

[回到 Shifu](../README.zh-CN.md)

### 0.4.45 预发布 · 2026-12-31

- **在分屏的窗格之间点来点去，终端不再改变大小。** Agent 用 `shifu ask --you` 问你时，问题和按钮现在显示在问它的那个对话自己的窗格里；以前每点到另一个窗格，所有终端都会变一次大小，第一次拖选文字也选不上。两个并排的对话都有问题时，各自显示各自的。等批准或 Agent 自己的菜单开着时，还是先只显示那个，问题的位置先空着。
- **Mac 很忙时，发给 Agent 的消息不容易再停在输入框里。** 以前 Shifu 在 0.3 秒后只看一眼，输入框里还没显示出消息就放弃，不按回车。现在会接着看大约三秒，等框里只有这条消息、而且显示完整了才按回车。再慢就和以前一样：消息留在框里，不会自动发出，发消息的一方会知道。
- **手机网页会显示 Agent 问你的问题。** 对话列表里会标出哪个对话有问题等你回答；点开它，终端上方显示问题和每个选项。回答照旧，在终端或底部的回复框里打字。睡着的对话在手机上还打不开，它的问题要在 Mac 上看。需要更新 Mac 上的 App，并重新启动一次远程访问；经中继打开网页的，还要更新中继服务器上的网页文件，再刷新手机上的网页，刷新前先把写了一半的字发出去或复制下来。
- **从 0.4.43 或更早的版本更新过来：** Agent 用 `shifu ask --you` 问你的问题，在打开的对话里就能按按钮回答；Agent 在回复末尾问你的话会留在对话那一行（「之前问过：…」）；做完的任务不用你签收，也能移入「历史任务」，只有最后一次签收是要求修改的还会留下；Shifu 开着的时候大约每天检查一次新版本，只提醒、不安装；打字发出的答复和回复，在 Shifu 收下之前一直存着。见 [0.4.44 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.44-preview.1)。
- **从 0.4.42 或更早的版本更新过来：** 进程监控里的「关掉 … 个在等回复的对话」不会再丢掉写了一半的回复，在回答抽屉里接着打下一条消息时它不会自己关上，「在 Finder 中打开」只显示、不会启动任何东西；只打开看了一眼的睡着的对话，和 Codex 压缩过的历史记录，不再拦住「历史任务」；更新以前就已经打开过的对话，要等它再做完一轮。见 [0.4.43 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.43-preview.1)。
- **从 0.4.41 或更早的版本更新过来：** 在 Mac 上，Shifu 会尝试把 Codex 对话可以同时打开的文件从 256 个提高到 4096 个（系统允许的更少就到那个数，提高不了也照常启动），长对话里的钩子和命令不容易再因为 “Too many open files” 启动不了。更新前就开着的对话，要重新开始或恢复以后才有新的上限，之前请先把里面写了还没发送的字发出去或复制下来。见 [0.4.42 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.42-preview.1)。
- **从 0.4.40 或更早的版本更新过来：** 做完的任务可以在菜单里移入「历史任务」，叫醒休眠的对话时，会先确认接回的是原来那个，再送消息（少数情况下 Codex 证明不了，Shifu 会等满 30 秒，核对过程序和空的输入框再送）。更新以前就睡着的对话，如果是在一段长回复的最后才提问，那个问题 Shifu 看不出来，把它的任务移走之前请自己看一眼。见 [0.4.41 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.41-preview.1)。
- **从 0.4.39 或更早的版本更新过来，在自己的终端里开过 Agent 的（`shifu` 工作台、不带 `--task` 的 `shifu new`、`shifu qwen`），请看一次 `~/.shifu/settings.json`：** 里面的 `"agent_permissions": "bypass"` 可能是旧版自己写的，这会让 Agent 不经询问就改文件、执行命令。不是你自己选的，就改成 `"own"`。长时间刷屏的对话占用的内存应该会更少，`shifu end` 和自动休眠也能认出新版 Codex 的空输入框。见 [0.4.40 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.40-preview.1)。
- **从 0.4.38 或更早的版本更新过来：** Mac 没有重启、只是重新登录过以后，更早打开的对话里也能连续使用电脑操作；每次读取和动作发出去之前，都会再确认屏幕没有锁。通过 MCP 使用电脑操作的对话，重新开始或恢复以后才用上这些确认；它用的是另外装的 `shifu` 的话，先从这一版的安装包重装。重新开始之前，请先把里面写了还没发送的字发出去或复制下来。侧栏里有几个对话的任务，标题只占一行，点正在看的任务的标题只会收起或展开。见 [0.4.39 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.39-preview.1)。
- **从 0.4.37 或更早的版本更新，更新前请先处理手机网页上写了还没发送的回复。** 更新以后要在手机上把网页重新载入一次，才能用上修好的网页，而重新载入会清掉网页上写的字。所以先确认每条回复都发出去了：输入框变空才算发送成功，变空以前不要返回列表；没有变空，就把字复制到备忘录之类的地方。已经回到列表的，字看不见，但还在：把手机横过来，列表旁边会出现输入框；小屏手机上没有出现的话，在浏览器的菜单里把网页缩小，比如缩到 75%，再从那里复制。复制好以前，不要点那个对话，不要退出登录（或「忘记此设备」）、重新配对或关掉网页；网页问要不要清空回复时，选取消。**怎么都看不到、又还需要那些字的，先不要重新载入网页。** 用上修好的网页以后，点开对话和退出登录，要清空写好的字之前都会先问；重新载入还是会直接清掉。如果用自己的中继服务器打开手机网页，或者把远程服务单独装在 `~/.shifu/remote`，要先更新那里的网页，再重新载入；更新以前还是老样子。见 [0.4.38 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.38-preview.1)。
- **从 0.4.36 或更早的版本更新，更新前请看：在 Shifu 里写了还没发送的回复，请先发送，或逐条复制到备忘录之类的地方**，正在编辑的任务目标请先保存。更新会重启 Shifu，那些版本不会问，这些字就没有了。从 0.4.37 起，点「更新并重启」会先说出是哪些，下次打开时它们也在侧栏的一条通知里；暂存不了的话，更新前会告诉你。
- **从 0.4.34 或更早的版本更新，更新前请看：想留的电脑操作截图，请先复制到 `~/.shifu` 以外、你自己的文件夹。** 从 0.4.35 起，这些截图只保留 7 天，以前一直留着。更新后的第一次清理，会永久删除 `~/.shifu/computer/screenshots/` 里超过 7 天的截图；在原处改名或修改，不一定留得住。清理在电脑操作的后台进程启动时进行，这个进程一直开着的话每天再做一次；具体删哪些文件，见 [0.4.35 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1)。已经是 0.4.35 或更新的，这一点没有变化。
- **从 0.4.36 或更早的版本更新过来，侧栏不一样了。** 项目下面的每一行写出要不要你，12 小时内有变化的还写出上次说了什么；「在等你」分成「需要你」和「做完了」两组，见 [0.4.37 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.37-preview.1)。从 0.4.35 或更早的版本更新过来，「在等你」在左边的铃铛后面，提问看过以后默认会离开它，见 [0.4.36 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.36-preview.1)。
- 已知问题：手机网页上退出登录如果一直没有完成、输入框点不动，请重新载入网页。侧栏收起时给 Bot 改名，新名字不能用（比如太长）时没有提示，只是变回原来的名字。打开一个对话的时候，你要是已经去别的输入框里打字，键盘可能会被它拿走。有消息在等一个 Codex 对话时，如果你在那里输入 `/new`，这条消息可能会进到新的对话里，以前的版本也是这样。
- 另外安装的 `shifu` 命令行（比如 `~/.cargo/bin/shifu`）不会跟着 App 更新，请用这一版的安装包重新装一次。0.4.35 到 0.4.44 的还能用，但没有这一版的修复；更早的往某个对话写过东西以后，那个对话里没回答的 `shifu ask --you` 问题可能会消失。
- **从 0.4.34 或更早的版本更新，更新后请做：** 用远程连接的，在「远程连接」里停用再启用一次，新版本才会接手；用了「登录后启动」的，再勾选一次。Agent 在更新以前用 `shifu ask --you` 问的问题，还是会在它开始下一轮时、或你打开正在睡的那个对话时离开。跳过了几版的，还改了什么见[中间各版的说明](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md)。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，macOS 授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。从 0.4.19 起，Agent 要用电脑，还得先由你批准，Shifu 里的对话按任务批准；从更早的版本更新过来时，更新中一直开着的对话要重新启动或恢复一次（先把输入框里没发出的字发出去或复制下来），里面用 `shifu computer` 命令的 Agent 才能申请。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.44 预发布 · 2026-12-31

- **Agent 问你的问题，在打开的对话里就能按按钮回答。** Agent 用 `shifu ask --you` 问你时，问题、它的选项（最多四个按钮）和「其他答复…」现在也显示在终端下面，从问它的那一轮结束，一直到回答完、撤回、换成新的问题，或者你在那个对话里说了话，看过以后也在。按钮只有醒着的 Claude 和 Codex 对话有，别的只显示问题。在终端里打字回答照旧，键盘不会被拿走；等批准或 Agent 自己的菜单开着时，先只显示那个。写了一半的答复留在它的对话里，切换标签不会丢。分屏时，它显示在所有窗格下面，问的是正在用的那个对话；有这样的问题开着时，在窗格之间点来点去会让终端改变大小，第一次拖选文字可能选不上，再拖一次就好。手机页面上没有这些按钮，请在终端里看问题、打字回答。Shifu 也会告诉新开工的 Agent：要你选择或许可的事只这样问，不在回复末尾再写一遍。原来终端下面的「放回「在等你」」没有了；看过的回复仍可以右键选「标为未读」，Agent 在干活时除外。
- **Agent 在回复末尾问你的话，不会再被后来的消息盖住。** 后台任务做完，或别的对话发来消息，都会让 Agent 接着开一轮，以前它刚问你的问题就从侧栏里消失了。现在对话自己那一行会写着「之前问过：…」，直到你在那个对话里说了话、点旁边的 ×，或者它又问了你新的问题。它眼下在等批准、等你选菜单或等你按按钮回答时，先显示那个，之前的问题悬停可看。「在等你」的数字和通知不变。
- **做完的任务不用你签收，也能移入「历史任务」。** 以前任务里的对话签过收以后，还要等你签收才能移走。现在不用等了；最后一次签收是要求修改的，不管是谁签的，任务还会留在列表里。其他条件不变，比如还有没回答的问题时不能移。更新以前移走的任务里，如果有对话和你都签过字的，更新后可能会回到列表一次，再移走就好。
- **Shifu 开着的时候也会提醒有新版本。** 以前只在刚打开时检查，一直开着就看不到。现在大约每天检查一次，还是只提醒，不会自己安装；在设置里关掉更新检查的，照旧不检查。
- **打字发出的答复和回复，在 Shifu 收下之前一直存着。** 以前刚按下发送 Shifu 就关了，那段字可能会丢；现在下次打开时，会在通知里给你看。
- **从 0.4.42 或更早的版本更新过来：** 进程监控里的「关掉 … 个在等回复的对话」不会再丢掉写了一半的回复，在回答抽屉里接着打下一条消息时它不会自己关上，「在 Finder 中打开」只显示、不会启动任何东西；只打开看了一眼的睡着的对话，和 Codex 压缩过的历史记录，不再拦住「历史任务」；更新以前就已经打开过的对话，要等它再做完一轮。见 [0.4.43 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.43-preview.1)。
- **从 0.4.41 或更早的版本更新过来：** 在 Mac 上，Shifu 会尝试把 Codex 对话可以同时打开的文件从 256 个提高到 4096 个（系统允许的更少就到那个数，提高不了也照常启动），长对话里的钩子和命令不容易再因为 “Too many open files” 启动不了。更新前就开着的对话，要重新开始或恢复以后才有新的上限，之前请先把里面写了还没发送的字发出去或复制下来。见 [0.4.42 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.42-preview.1)。
- **从 0.4.40 或更早的版本更新过来：** 做完的任务可以在菜单里移入「历史任务」，叫醒休眠的对话时，会先确认接回的是原来那个，再送消息（少数情况下 Codex 证明不了，Shifu 会等满 30 秒，核对过程序和空的输入框再送）。更新以前就睡着的对话，如果是在一段长回复的最后才提问，那个问题 Shifu 看不出来，把它的任务移走之前请自己看一眼。见 [0.4.41 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.41-preview.1)。
- **从 0.4.39 或更早的版本更新过来，在自己的终端里开过 Agent 的（`shifu` 工作台、不带 `--task` 的 `shifu new`、`shifu qwen`），请看一次 `~/.shifu/settings.json`：** 里面的 `"agent_permissions": "bypass"` 可能是旧版自己写的，这会让 Agent 不经询问就改文件、执行命令。不是你自己选的，就改成 `"own"`。长时间刷屏的对话占用的内存应该会更少，`shifu end` 和自动休眠也能认出新版 Codex 的空输入框。见 [0.4.40 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.40-preview.1)。
- **从 0.4.38 或更早的版本更新过来：** Mac 没有重启、只是重新登录过以后，更早打开的对话里也能连续使用电脑操作；每次读取和动作发出去之前，都会再确认屏幕没有锁。通过 MCP 使用电脑操作的对话，重新开始或恢复以后才用上这些确认；它用的是另外装的 `shifu` 的话，先从这一版的安装包重装。重新开始之前，请先把里面写了还没发送的字发出去或复制下来。侧栏里有几个对话的任务，标题只占一行，点正在看的任务的标题只会收起或展开。见 [0.4.39 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.39-preview.1)。
- **从 0.4.37 或更早的版本更新，更新前请先处理手机网页上写了还没发送的回复。** 更新以后要在手机上把网页重新载入一次，才能用上修好的网页，而重新载入会清掉网页上写的字。所以先确认每条回复都发出去了：输入框变空才算发送成功，变空以前不要返回列表；没有变空，就把字复制到备忘录之类的地方。已经回到列表的，字看不见，但还在：把手机横过来，列表旁边会出现输入框；小屏手机上没有出现的话，在浏览器的菜单里把网页缩小，比如缩到 75%，再从那里复制。复制好以前，不要点那个对话，不要退出登录（或「忘记此设备」）、重新配对或关掉网页；网页问要不要清空回复时，选取消。**怎么都看不到、又还需要那些字的，先不要重新载入网页。** 用上修好的网页以后，点开对话和退出登录，要清空写好的字之前都会先问；重新载入还是会直接清掉。如果用自己的中继服务器打开手机网页，或者把远程服务单独装在 `~/.shifu/remote`，要先更新那里的网页，再重新载入；更新以前还是老样子。见 [0.4.38 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.38-preview.1)。
- **从 0.4.36 或更早的版本更新，更新前请看：在 Shifu 里写了还没发送的回复，请先发送，或逐条复制到备忘录之类的地方**，正在编辑的任务目标请先保存。更新会重启 Shifu，那些版本不会问，这些字就没有了。从 0.4.37 起，点「更新并重启」会先说出是哪些，下次打开时它们也在侧栏的一条通知里；暂存不了的话，更新前会告诉你。
- **从 0.4.34 或更早的版本更新，更新前请看：想留的电脑操作截图，请先复制到 `~/.shifu` 以外、你自己的文件夹。** 从 0.4.35 起，这些截图只保留 7 天，以前一直留着。更新后的第一次清理，会永久删除 `~/.shifu/computer/screenshots/` 里超过 7 天的截图；在原处改名或修改，不一定留得住。清理在电脑操作的后台进程启动时进行，这个进程一直开着的话每天再做一次；具体删哪些文件，见 [0.4.35 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1)。已经是 0.4.35 或更新的，这一点没有变化。
- **从 0.4.36 或更早的版本更新过来，侧栏不一样了。** 项目下面的每一行写出要不要你，12 小时内有变化的还写出上次说了什么；「在等你」分成「需要你」和「做完了」两组，见 [0.4.37 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.37-preview.1)。从 0.4.35 或更早的版本更新过来，「在等你」在左边的铃铛后面，提问看过以后默认会离开它，见 [0.4.36 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.36-preview.1)。
- 已知问题：手机网页上退出登录如果一直没有完成、输入框点不动，请重新载入网页。侧栏收起时给 Bot 改名，新名字不能用（比如太长）时没有提示，只是变回原来的名字。打开一个对话的时候，你要是已经去别的输入框里打字，键盘可能会被它拿走。有消息在等一个 Codex 对话时，如果你在那里输入 `/new`，这条消息可能会进到新的对话里，以前的版本也是这样。
- 另外安装的 `shifu` 命令行（比如 `~/.cargo/bin/shifu`）不会跟着 App 更新，请用这一版的安装包重新装一次。0.4.35 到 0.4.43 的还能用，但没有这一版的修复；更早的往某个对话写过东西以后，那个对话里没回答的 `shifu ask --you` 问题可能会消失。
- **从 0.4.34 或更早的版本更新，更新后请做：** 用远程连接的，在「远程连接」里停用再启用一次，新版本才会接手；用了「登录后启动」的，再勾选一次。Agent 在更新以前用 `shifu ask --you` 问的问题，还是会在它开始下一轮时、或你打开正在睡的那个对话时离开。跳过了几版的，还改了什么见[中间各版的说明](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md)。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，macOS 授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。从 0.4.19 起，Agent 要用电脑，还得先由你批准，Shifu 里的对话按任务批准；从更早的版本更新过来时，更新中一直开着的对话要重新启动或恢复一次（先把输入框里没发出的字发出去或复制下来），里面用 `shifu computer` 命令的 Agent 才能申请。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.43 预发布 · 2026-12-30

- **「关掉 … 个在等回复的对话」不会再丢掉没发送的字。** 进程监控里的这个按钮，以前会把输入框里写了一半的回复一起关掉。现在输入框里有字、或者 Shifu 看不清输入框的对话不会关，并写出原因；这里也只列出 Claude 和 Codex 的对话。
- **在回答抽屉里接着打下一条消息时，抽屉不会自己关上了。** 以前答完大约一秒它就关上，后面打的字会跑到下面那个对话里。现在你在打下一条的时候，它会开着，由你来关。只是回答的，照常自己关上；Shifu 分不清的时候也会开着。
- **「在 Finder 中打开」只会显示，不会启动任何东西。** 终端里的文件夹链接如果指向一个应用程序，以前点这一项会启动它。现在 Shifu 只让 Finder 显示那个文件夹里的一项；空文件夹和应用程序，则显示它自己。`shifu` 工作台菜单里的「在 Finder 打开」也一样。
- **「历史任务」少拦几种情况。** 打开一个睡着的对话只是看一眼、没有再让它做事的，它的任务照样可以移入历史任务，和它睡着时一样；对话里还有没回答的问题时，还是不能移；更新以前就已经打开过的，要等它再做完一轮。Codex 压缩过的历史记录现在也能读，不会再因为「读不了」而拦下来。拦下来时，说明也更清楚了。
- **进程监控的「查看本机占用」把 Codex 压缩过的对话算对了**，不再当成找不到的文件。
- **`shifu end` 和自动休眠因为输入框而没有关掉一个对话时，会说清楚是哪一种：** 里面像是有没发送的字、看不出是不是空的，或者终端读取失败。
- **从 0.4.41 或更早的版本更新过来：** 在 Mac 上，Shifu 会尝试把 Codex 对话可以同时打开的文件从 256 个提高到 4096 个（系统允许的更少就到那个数，提高不了也照常启动），长对话里的钩子和命令不容易再因为 “Too many open files” 启动不了。更新前就开着的对话，要重新开始或恢复以后才有新的上限，之前请先把里面写了还没发送的字发出去或复制下来。见 [0.4.42 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.42-preview.1)。
- **从 0.4.40 或更早的版本更新过来：** 做完的任务可以在菜单里移入「历史任务」，叫醒休眠的对话时，会先确认接回的是原来那个，再送消息（少数情况下 Codex 证明不了，Shifu 会等满 30 秒，核对过程序和空的输入框再送）。更新以前就睡着的对话，如果是在一段长回复的最后才提问，那个问题 Shifu 看不出来，把它的任务移走之前请自己看一眼。见 [0.4.41 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.41-preview.1)。
- **从 0.4.39 或更早的版本更新过来，在自己的终端里开过 Agent 的（`shifu` 工作台、不带 `--task` 的 `shifu new`、`shifu qwen`），请看一次 `~/.shifu/settings.json`：** 里面的 `"agent_permissions": "bypass"` 可能是旧版自己写的，这会让 Agent 不经询问就改文件、执行命令。不是你自己选的，就改成 `"own"`。长时间刷屏的对话占用的内存应该会更少，`shifu end` 和自动休眠也能认出新版 Codex 的空输入框。见 [0.4.40 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.40-preview.1)。
- **从 0.4.38 或更早的版本更新过来：** Mac 没有重启、只是重新登录过以后，更早打开的对话里也能连续使用电脑操作；每次读取和动作发出去之前，都会再确认屏幕没有锁。通过 MCP 使用电脑操作的对话，重新开始或恢复以后才用上这些确认；它用的是另外装的 `shifu` 的话，先从这一版的安装包重装。重新开始之前，请先把里面写了还没发送的字发出去或复制下来。侧栏里有几个对话的任务，标题只占一行，点正在看的任务的标题只会收起或展开。见 [0.4.39 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.39-preview.1)。
- **从 0.4.37 或更早的版本更新，更新前请先处理手机网页上写了还没发送的回复。** 更新以后要在手机上把网页重新载入一次，才能用上修好的网页，而重新载入会清掉网页上写的字。所以先确认每条回复都发出去了：输入框变空才算发送成功，变空以前不要返回列表；没有变空，就把字复制到备忘录之类的地方。已经回到列表的，字看不见，但还在：把手机横过来，列表旁边会出现输入框；小屏手机上没有出现的话，在浏览器的菜单里把网页缩小，比如缩到 75%，再从那里复制。复制好以前，不要点那个对话，不要退出登录（或「忘记此设备」）、重新配对或关掉网页；网页问要不要清空回复时，选取消。**怎么都看不到、又还需要那些字的，先不要重新载入网页。** 用上修好的网页以后，点开对话和退出登录，要清空写好的字之前都会先问；重新载入还是会直接清掉。如果用自己的中继服务器打开手机网页，或者把远程服务单独装在 `~/.shifu/remote`，要先更新那里的网页，再重新载入；更新以前还是老样子。见 [0.4.38 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.38-preview.1)。
- **从 0.4.36 或更早的版本更新，更新前请看：在 Shifu 里写了还没发送的回复，请先发送，或逐条复制到备忘录之类的地方**，正在编辑的任务目标请先保存。更新会重启 Shifu，那些版本不会问，这些字就没有了。从 0.4.37 起，点「更新并重启」会先说出是哪些，下次打开时它们也在侧栏的一条通知里；暂存不了的话，更新前会告诉你。
- **从 0.4.34 或更早的版本更新，更新前请看：想留的电脑操作截图，请先复制到 `~/.shifu` 以外、你自己的文件夹。** 从 0.4.35 起，这些截图只保留 7 天，以前一直留着。更新后的第一次清理，会永久删除 `~/.shifu/computer/screenshots/` 里超过 7 天的截图；在原处改名或修改，不一定留得住。清理在电脑操作的后台进程启动时进行，这个进程一直开着的话每天再做一次；具体删哪些文件，见 [0.4.35 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1)。已经是 0.4.35 或更新的，这一点没有变化。
- **从 0.4.36 或更早的版本更新过来，侧栏不一样了。** 项目下面的每一行写出要不要你，12 小时内有变化的还写出上次说了什么；「在等你」分成「需要你」和「做完了」两组，见 [0.4.37 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.37-preview.1)。从 0.4.35 或更早的版本更新过来，「在等你」在左边的铃铛后面，提问看过以后默认会离开它，见 [0.4.36 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.36-preview.1)。
- 已知问题：手机网页上退出登录如果一直没有完成、输入框点不动，请重新载入网页。侧栏收起时给 Bot 改名，新名字不能用（比如太长）时没有提示，只是变回原来的名字。打开一个对话的时候，你要是已经去别的输入框里打字，键盘可能会被它拿走。有消息在等一个 Codex 对话时，如果你在那里输入 `/new`，这条消息可能会进到新的对话里，以前的版本也是这样。
- 另外安装的 `shifu` 命令行（比如 `~/.cargo/bin/shifu`）不会跟着 App 更新，请用这一版的安装包重新装一次。0.4.35 到 0.4.42 的还能用，但没有这一版的修复；更早的往某个对话写过东西以后，那个对话里没回答的 `shifu ask --you` 问题可能会消失。
- **从 0.4.34 或更早的版本更新，更新后请做：** 用远程连接的，在「远程连接」里停用再启用一次，新版本才会接手；用了「登录后启动」的，再勾选一次。Agent 在更新以前用 `shifu ask --you` 问的问题，还是会在它开始下一轮时、或你打开正在睡的那个对话时离开。跳过了几版的，还改了什么见[中间各版的说明](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md)。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，macOS 授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。从 0.4.19 起，Agent 要用电脑，还得先由你批准，Shifu 里的对话按任务批准；从更早的版本更新过来时，更新中一直开着的对话要重新启动或恢复一次（先把输入框里没发出的字发出去或复制下来），里面用 `shifu computer` 命令的 Agent 才能申请。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.42 预发布 · 2026-12-29

- **在 Mac 上，Codex 对话可以同时打开更多文件了。** macOS 默认只让一个程序同时打开 256 个文件，而 Codex 每用一个工具都要占几个。对话长了可能会用完，之后钩子和命令就会因为 “Too many open files”（打开的文件过多）启动不了。现在 Shifu 新建或接回 Codex 对话时，会尝试把上限提高到 4096；系统允许的比这少，就提高到系统允许的数，本来就更高的不变，提高不了也照常启动。更新前就开着的对话，要重新开始或恢复以后才有新的上限，之前请先把里面写了还没发送的字发出去或复制下来；睡着的对话醒来时就会有。其他 Agent 和系统设置都不变。这只是给了更多余地：Codex 要是一直不关文件，还是可能用完，只是会晚很多。
- **从 0.4.40 或更早的版本更新过来：** 做完的任务可以在菜单里移入「历史任务」，叫醒休眠的对话时，会先确认接回的是原来那个，再送消息（少数情况下 Codex 证明不了，Shifu 会等满 30 秒，核对过程序和空的输入框再送）。更新以前就睡着的对话，如果是在一段长回复的最后才提问，那个问题 Shifu 看不出来，把它的任务移走之前请自己看一眼；睡着的任务请在打开它之前移。见 [0.4.41 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.41-preview.1)。
- **从 0.4.39 或更早的版本更新过来，在自己的终端里开过 Agent 的（`shifu` 工作台、不带 `--task` 的 `shifu new`、`shifu qwen`），请看一次 `~/.shifu/settings.json`：** 里面的 `"agent_permissions": "bypass"` 可能是旧版自己写的，这会让 Agent 不经询问就改文件、执行命令。不是你自己选的，就改成 `"own"`。长时间刷屏的对话占用的内存应该会更少，`shifu end` 和自动休眠也能认出新版 Codex 的空输入框。见 [0.4.40 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.40-preview.1)。
- **从 0.4.38 或更早的版本更新过来：** Mac 没有重启、只是重新登录过以后，更早打开的对话里也能连续使用电脑操作；每次读取和动作发出去之前，都会再确认屏幕没有锁。通过 MCP 使用电脑操作的对话，重新开始或恢复以后才用上这些确认；它用的是另外装的 `shifu` 的话，先从这一版的安装包重装。重新开始之前，请先把里面写了还没发送的字发出去或复制下来。侧栏里有几个对话的任务，标题只占一行，点正在看的任务的标题只会收起或展开。见 [0.4.39 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.39-preview.1)。
- **从 0.4.37 或更早的版本更新，更新前请先处理手机网页上写了还没发送的回复。** 更新以后要在手机上把网页重新载入一次，才能用上修好的网页，而重新载入会清掉网页上写的字。所以先确认每条回复都发出去了：输入框变空才算发送成功，变空以前不要返回列表；没有变空，就把字复制到备忘录之类的地方。已经回到列表的，字看不见，但还在：把手机横过来，列表旁边会出现输入框；小屏手机上没有出现的话，在浏览器的菜单里把网页缩小，比如缩到 75%，再从那里复制。复制好以前，不要点那个对话，不要退出登录（或「忘记此设备」）、重新配对或关掉网页；网页问要不要清空回复时，选取消。**怎么都看不到、又还需要那些字的，先不要重新载入网页。** 用上修好的网页以后，点开对话和退出登录，要清空写好的字之前都会先问；重新载入还是会直接清掉。如果用自己的中继服务器打开手机网页，或者把远程服务单独装在 `~/.shifu/remote`，要先更新那里的网页，再重新载入；更新以前还是老样子。见 [0.4.38 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.38-preview.1)。
- **从 0.4.36 或更早的版本更新，更新前请看：在 Shifu 里写了还没发送的回复，请先发送，或逐条复制到备忘录之类的地方**，正在编辑的任务目标请先保存。更新会重启 Shifu，那些版本不会问，这些字就没有了。从 0.4.37 起，点「更新并重启」会先说出是哪些，下次打开时它们也在侧栏的一条通知里；暂存不了的话，更新前会告诉你。
- **从 0.4.34 或更早的版本更新，更新前请看：想留的电脑操作截图，请先复制到 `~/.shifu` 以外、你自己的文件夹。** 从 0.4.35 起，这些截图只保留 7 天，以前一直留着。更新后的第一次清理，会永久删除 `~/.shifu/computer/screenshots/` 里超过 7 天的截图；在原处改名或修改，不一定留得住。清理在电脑操作的后台进程启动时进行，这个进程一直开着的话每天再做一次；具体删哪些文件，见 [0.4.35 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1)。已经是 0.4.35 或更新的，这一点没有变化。
- **从 0.4.36 或更早的版本更新过来，侧栏不一样了。** 项目下面的每一行写出要不要你，12 小时内有变化的还写出上次说了什么；「在等你」分成「需要你」和「做完了」两组，见 [0.4.37 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.37-preview.1)。从 0.4.35 或更早的版本更新过来，「在等你」在左边的铃铛后面，提问看过以后默认会离开它，见 [0.4.36 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.36-preview.1)。
- 已知问题：手机网页上退出登录如果一直没有完成、输入框点不动，请重新载入网页。侧栏收起时给 Bot 改名，新名字不能用（比如太长）时没有提示，只是变回原来的名字。打开一个对话的时候，你要是已经去别的输入框里打字，键盘可能会被它拿走。有消息在等一个 Codex 对话时，如果你在那里输入 `/new`，这条消息可能会进到新的对话里，以前的版本也是这样。
- 另外安装的 `shifu` 命令行（比如 `~/.cargo/bin/shifu`）不会跟着 App 更新，请用这一版的安装包重新装一次。0.4.35 到 0.4.41 的还能用，但没有这一版的修复；更早的往某个对话写过东西以后，那个对话里没回答的 `shifu ask --you` 问题可能会消失。
- **从 0.4.34 或更早的版本更新，更新后请做：** 用远程连接的，在「远程连接」里停用再启用一次，新版本才会接手；用了「登录后启动」的，再勾选一次。Agent 在更新以前用 `shifu ask --you` 问的问题，还是会在它开始下一轮时、或你打开正在睡的那个对话时离开。跳过了几版的，还改了什么见[中间各版的说明](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md)。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，macOS 授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。从 0.4.19 起，Agent 要用电脑，还得先由你批准，Shifu 里的对话按任务批准；从更早的版本更新过来时，更新中一直开着的对话要重新启动或恢复一次（先把输入框里没发出的字发出去或复制下来），里面用 `shifu computer` 命令的 Agent 才能申请。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.41 预发布 · 2026-12-29

- **做完的任务可以收进「历史任务」。** 在任务的菜单里点「移入历史任务」，它就从列表收到同一个项目下面的「历史任务」里，在那里还能看最近几条交接的摘要，打开里面认得出的本机文件链接（认不出的可以在 Finder 里找），也随时能移回任务列表。只改这台 Mac 上的显示：对话、文件和签收记录都不动。还有没回答的问题、没发出去的字、没送到的消息或正在运行的程序，或者 Shifu 核对不了时，任务不能移：里面有 Claude 和 Codex 以外的 Agent 的任务都算在内；对话没有睡着就结束了的也是，先重新打开它、让它做完一轮再移。已经睡着的任务，请在打开它之前移：打开以后，要等它再做完一轮才能移。更新以前就睡着、又在一段长回复的最后才提问的对话，那个问题 Shifu 看不出来，移之前请自己看一眼。移走的任务会一直留在那里，直到里面有新消息、有事需要你或成员有变动，才自己回到列表；一时核对不了时，它会先显示在列表里，查清了再收回去。
- **叫醒休眠的对话时，Shifu 会先确认接回的就是原来那个对话，再把消息送进去。** 启动再慢，消息也会在它回来以后送到。少数情况下 Codex 没有办法证明接回的是哪个对话，Shifu 会等满 30 秒，确认还是它自己启动的那个程序、输入框也是空的，再送进去。Agent 刚启动就退出时，对话仍然算睡着，可以再试，不再变成已退出；由后台程序叫醒时也能找到 Agent 的命令。消息要排队时，`shifu tell` 等命令会分开说明它是「未入队」「已排队」「送达未确认」还是「已收到」；显示「送达未确认」时，消息可能还在送、也可能已经送到：先用 `shifu inbox <对话> <编号>` 查，再看一眼那个对话，弄清以前不要重发，不然对方可能收到两次。
- 打开 Shifu 时，正在进行的 Codex 对话有没有问题等你回答，会先查，不再等其他历史记录读完。
- 应该会更省内存和处理器：切走的任务里已经断开的终端会马上放掉，Mac 内存紧张时少留一些后台终端（Shifu 看得出有没发出的字、用滚轮往回翻过或正在拖入文件的，不会因此放掉；最多留六个、最多留十分钟的老规则照旧），切回去时重新连上，会慢一点点，对话本身一直在运行；长文本预览只读要显示的开头；关掉的文件标签不再留着图片和 PDF；自动休眠先查有没有程序在运行，有的话就不再读整份 Codex 记录。这些只用造出来的数据量过，没有在装好的 App 里量过。
- 「进程监控」里多了「查看本机占用」：点了才统计 Codex 会话占多少磁盘，其中多少属于 Shifu 里认得出的对话，还有附件和电脑操作截图。它只看文件的大小、编号和修改时间，Codex 自己的索引里的会话编号、路径和从属关系，以及这台 Mac 的识别码（只留在本机），不读对话内容，也不删任何东西；这次没统计全时，会说明，并保留上一次完整的数字。
- 在 Mac 上收起侧栏以后，左上角的窗口按钮不再挡住「你不在时」那一行。
- **从 0.4.39 或更早的版本更新过来，在自己的终端里开过 Agent 的（`shifu` 工作台、不带 `--task` 的 `shifu new`、`shifu qwen`），请看一次 `~/.shifu/settings.json`：** 里面的 `"agent_permissions": "bypass"` 可能是旧版自己写的，这会让 Agent 不经询问就改文件、执行命令。不是你自己选的，就改成 `"own"`。长时间刷屏的对话占用的内存应该会更少，`shifu end` 和自动休眠也能认出新版 Codex 的空输入框。见 [0.4.40 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.40-preview.1)。
- **从 0.4.38 或更早的版本更新过来：** Mac 没有重启、只是重新登录过以后，更早打开的对话里也能连续使用电脑操作；每次读取和动作发出去之前，都会再确认屏幕没有锁。通过 MCP 使用电脑操作的对话，重新开始或恢复以后才用上这些确认；它用的是另外装的 `shifu` 的话，先从这一版的安装包重装。重新开始之前，请先把里面写了还没发送的字发出去或复制下来。侧栏里有几个对话的任务，标题只占一行，点正在看的任务的标题只会收起或展开。见 [0.4.39 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.39-preview.1)。
- **从 0.4.37 或更早的版本更新，更新前请先处理手机网页上写了还没发送的回复。** 更新以后要在手机上把网页重新载入一次，才能用上修好的网页，而重新载入会清掉网页上写的字。所以先确认每条回复都发出去了：输入框变空才算发送成功，变空以前不要返回列表；没有变空，就把字复制到备忘录之类的地方。已经回到列表的，字看不见，但还在：把手机横过来，列表旁边会出现输入框；小屏手机上没有出现的话，在浏览器的菜单里把网页缩小，比如缩到 75%，再从那里复制。复制好以前，不要点那个对话，不要退出登录（或「忘记此设备」）、重新配对或关掉网页；网页问要不要清空回复时，选取消。**怎么都看不到、又还需要那些字的，先不要重新载入网页。** 用上修好的网页以后，点开对话和退出登录，要清空写好的字之前都会先问；重新载入还是会直接清掉。如果用自己的中继服务器打开手机网页，或者把远程服务单独装在 `~/.shifu/remote`，要先更新那里的网页，再重新载入；更新以前还是老样子。见 [0.4.38 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.38-preview.1)。
- **从 0.4.36 或更早的版本更新，更新前请看：在 Shifu 里写了还没发送的回复，请先发送，或逐条复制到备忘录之类的地方**，正在编辑的任务目标请先保存。更新会重启 Shifu，那些版本不会问，这些字就没有了。从 0.4.37 起，点「更新并重启」会先说出是哪些，下次打开时它们也在侧栏的一条通知里；暂存不了的话，更新前会告诉你。
- **从 0.4.34 或更早的版本更新，更新前请看：想留的电脑操作截图，请先复制到 `~/.shifu` 以外、你自己的文件夹。** 从 0.4.35 起，这些截图只保留 7 天，以前一直留着。更新后的第一次清理，会永久删除 `~/.shifu/computer/screenshots/` 里超过 7 天的截图；在原处改名或修改，不一定留得住。清理在电脑操作的后台进程启动时进行，这个进程一直开着的话每天再做一次；具体删哪些文件，见 [0.4.35 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1)。已经是 0.4.35 或更新的，这一点没有变化。
- **从 0.4.36 或更早的版本更新过来，侧栏不一样了。** 项目下面的每一行写出要不要你，12 小时内有变化的还写出上次说了什么；「在等你」分成「需要你」和「做完了」两组，见 [0.4.37 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.37-preview.1)。从 0.4.35 或更早的版本更新过来，「在等你」在左边的铃铛后面，提问看过以后默认会离开它，见 [0.4.36 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.36-preview.1)。
- 已知问题：手机网页上退出登录如果一直没有完成、输入框点不动，请重新载入网页。侧栏收起时给 Bot 改名，新名字不能用（比如太长）时没有提示，只是变回原来的名字。打开一个对话的时候，你要是已经去别的输入框里打字，键盘可能会被它拿走。有消息在等一个 Codex 对话时，如果你在那里输入 `/new`，这条消息可能会进到新的对话里，以前的版本也是这样。
- 另外安装的 `shifu` 命令行（比如 `~/.cargo/bin/shifu`）不会跟着 App 更新，请用这一版的安装包重新装一次。0.4.35 到 0.4.40 的还能用，但没有这一版的修复；更早的往某个对话写过东西以后，那个对话里没回答的 `shifu ask --you` 问题可能会消失。
- **从 0.4.34 或更早的版本更新，更新后请做：** 用远程连接的，在「远程连接」里停用再启用一次，新版本才会接手；用了「登录后启动」的，再勾选一次。Agent 在更新以前用 `shifu ask --you` 问的问题，还是会在它开始下一轮时、或你打开正在睡的那个对话时离开。跳过了几版的，还改了什么见[中间各版的说明](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md)。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，macOS 授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。从 0.4.19 起，Agent 要用电脑，还得先由你批准，Shifu 里的对话按任务批准；从更早的版本更新过来时，更新中一直开着的对话要重新启动或恢复一次（先把输入框里没发出的字发出去或复制下来），里面用 `shifu computer` 命令的 Agent 才能申请。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.40 预发布 · 2026-12-27

- **在终端里直接开的 Agent，不会再自己变成免确认。** 以前就算在 App 里选了「按 Agent 自己的设置」，在自己的终端里运行 `shifu qwen`，或者不带 `--task` 的 `shifu new`，Agent 也可能不经询问就改文件、执行命令。App 里开的不受影响。**用过这些命令的，请看一次 `~/.shifu/settings.json`：** 里面的 `"agent_permissions": "bypass"` 可能是旧版自己写的，这一版不会替你改；想由各 Agent 自己的设置决定什么时候问，就改成 `"own"`。另外装的 `shifu` 命令行要重新装一次，才有这个修复。
- **长时间刷屏的对话，占用的内存应该会更少。** 终端连续输出时，Shifu 等窗口写完一批再取下一批。用测试程序量，窗口留下的内存明显减少，但不停刷新画面的对话会多用一点处理器：每个大约多占一个核心的 1–2%；安静的终端没有变化。在装好的 App 里还没有量过。
- 其他应该会省内存的地方：搜索对话时，留在内存里的文本有上限，超出的部分搜索时从原记录读取，很长的对话搜起来可能慢一点点；边改边搜时，正在进行的那次会做完，排队等着的只有最新的词。一次拖入多个文件时，逐个读取并保存副本，其中一个没存成，后面的就不再复制（超过 100 MB 的文件照旧不复制，能用原路径就用原路径）。定时的内存读数还没读完时，不再同时开始下一次定时读取。
- `shifu end` 和自动休眠能认出新版 Codex 上下有横线的空输入框，不再把空框当成有字而拒绝。框里有没发送的字时，仍然保留对话。Codex 自己的辅助程序还在运行时，对话仍然不会自动休眠。
- 从源码开发 Shifu 的：直接用 `scripts/dev/isolated-test.sh` 跑命令行、桌面 App 和远程服务的 `cargo test`、`check`、`clippy` 或 Clippy 脚本，也算进各工作区共用的构建缓存上限（自己指定了输出位置或 Cargo 配置的除外），没有要回收的时不再扫描全机打开的文件；`scripts/dev/check-frontend.sh` 检查一次已提交的桌面前端，结束后清掉自己装的依赖和构建文件。
- **从 0.4.38 或更早的版本更新过来：** Mac 没有重启、只是重新登录过以后，更早打开的对话里也能连续使用电脑操作；每次读取和动作发出去之前，都会再确认屏幕没有锁。通过 MCP 使用电脑操作的对话，重新开始或恢复以后才用上这些确认；它用的是另外装的 `shifu` 的话，先从这一版的安装包重装。重新开始之前，请先把里面写了还没发送的字发出去或复制下来。侧栏里有几个对话的任务，标题只占一行，点正在看的任务的标题只会收起或展开。见 [0.4.39 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.39-preview.1)。
- **从 0.4.37 或更早的版本更新，更新前请先处理手机网页上写了还没发送的回复。** 更新以后要在手机上把网页重新载入一次，才能用上修好的网页，而重新载入会清掉网页上写的字。所以先确认每条回复都发出去了：输入框变空才算发送成功，变空以前不要返回列表；没有变空，就把字复制到备忘录之类的地方。已经回到列表的，字看不见，但还在：把手机横过来，列表旁边会出现输入框；小屏手机上没有出现的话，在浏览器的菜单里把网页缩小，比如缩到 75%，再从那里复制。复制好以前，不要点那个对话，不要退出登录（或「忘记此设备」）、重新配对或关掉网页；网页问要不要清空回复时，选取消。**怎么都看不到、又还需要那些字的，先不要重新载入网页。** 用上修好的网页以后，点开对话和退出登录，要清空写好的字之前都会先问；重新载入还是会直接清掉。如果用自己的中继服务器打开手机网页，或者把远程服务单独装在 `~/.shifu/remote`，要先更新那里的网页，再重新载入；更新以前还是老样子。见 [0.4.38 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.38-preview.1)。
- **从 0.4.36 或更早的版本更新，更新前请看：在 Shifu 里写了还没发送的回复，请先发送，或逐条复制到备忘录之类的地方**，正在编辑的任务目标请先保存。更新会重启 Shifu，那些版本不会问，这些字就没有了。从 0.4.37 起，点「更新并重启」会先说出是哪些，下次打开时它们也在侧栏的一条通知里；暂存不了的话，更新前会告诉你。
- **从 0.4.34 或更早的版本更新，更新前请看：想留的电脑操作截图，请先复制到 `~/.shifu` 以外、你自己的文件夹。** 从 0.4.35 起，这些截图只保留 7 天，以前一直留着。更新后的第一次清理，会永久删除 `~/.shifu/computer/screenshots/` 里超过 7 天的截图；在原处改名或修改，不一定留得住。清理在电脑操作的后台进程启动时进行，这个进程一直开着的话每天再做一次；具体删哪些文件，见 [0.4.35 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1)。已经是 0.4.35 或更新的，这一点没有变化。
- **从 0.4.36 或更早的版本更新过来，侧栏不一样了。** 项目下面的每一行写出要不要你，12 小时内有变化的还写出上次说了什么；「在等你」分成「需要你」和「做完了」两组，见 [0.4.37 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.37-preview.1)。从 0.4.35 或更早的版本更新过来，「在等你」在左边的铃铛后面，提问看过以后会离开它，见 [0.4.36 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.36-preview.1)。
- 已知问题：手机网页上退出登录如果一直没有完成、输入框点不动，请重新载入网页。侧栏收起时给 Bot 改名，新名字不能用（比如太长）时没有提示，只是变回原来的名字。打开一个对话的时候，你要是已经去别的输入框里打字，键盘可能会被它拿走。
- 另外安装的 `shifu` 命令行（比如 `~/.cargo/bin/shifu`）不会跟着 App 更新，请用这一版的安装包重新装一次。0.4.35 到 0.4.39 的还能用，但没有这一版的修复；更早的往某个对话写过东西以后，那个对话里没回答的 `shifu ask --you` 问题可能会消失。
- **从 0.4.34 或更早的版本更新，更新后请做：** 用远程连接的，在「远程连接」里停用再启用一次，新版本才会接手；用了「登录后启动」的，再勾选一次。Agent 在更新以前用 `shifu ask --you` 问的问题，还是会在它开始下一轮时、或你打开正在睡的那个对话时离开。跳过了几版的，还改了什么见[中间各版的说明](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md)。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，macOS 授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。从 0.4.19 起，Agent 要用电脑，还得先由你批准，Shifu 里的对话按任务批准；从更早的版本更新过来时，更新中一直开着的对话要重新启动或恢复一次（先把输入框里没发出的字发出去或复制下来），里面用 `shifu computer` 命令的 Agent 才能申请。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.39 预发布 · 2026-12-27

- **Mac 没有重启、只是重新登录过以后，更早打开的对话里也能连续使用电脑操作了。** 以前在那些对话里，`shifu computer` 常常连不上辅助程序，或者做完一步就断开。现在能一直用下去；辅助程序真的启动不了时，会说明原因和该怎么办。
- 电脑操作更稳妥：每一次读取和动作，都会在辅助程序就绪以后、发出去之前再确认屏幕没有锁，等画面变化时的每次查看也一样，锁屏后的下一次查看就会结束等待；在 Mac 桌面会话以外的对话里（比如通过 SSH 开的），macOS 说不出屏幕有没有锁时，什么都不读也不发；要用前台或剪贴板时，还会再确认你没在用电脑。以前这次确认可能早于辅助程序启动，你在这中间点到别的地方，可能察觉不到。后面的步骤被拒绝时，会照实说前面已经做了什么。通过 MCP 使用电脑操作的对话，重新开始或恢复以后才用上这些确认；重新开始之前，请先把里面写了还没发送的字发出去或复制下来。
- 侧栏里有几个对话的任务，标题总是只占一行，下面不再列出状态统计（比如「已退出 +3」）和消息预览。任务收起时，鼠标停在任务名上可以看到状态，或者等你的那个对话的消息。点正在看的任务的标题，现在只会收起或展开；团队任务要回到组长那里，先展开再点它。
- 从源码开发 Shifu 的：自动构建会清理自己的缓存，全部加起来最多留 8 GiB，闲置 3 天的也清掉；已移除的工作区的缓存，不管多大多新都先清。正在用的和核对不了的会留着。
- **从 0.4.37 或更早的版本更新，更新前请先处理手机网页上写了还没发送的回复。** 更新以后要在手机上把网页重新载入一次，才能用上修好的网页，而重新载入会清掉网页上写的字。所以先确认每条回复都发出去了：输入框变空才算发送成功，变空以前不要返回列表；没有变空，就把字复制到备忘录之类的地方。已经回到列表的，字看不见，但还在：把手机横过来，列表旁边会出现输入框；小屏手机上没有出现的话，在浏览器的菜单里把网页缩小，比如缩到 75%，再从那里复制。复制好以前，不要点那个对话，不要退出登录、重新配对或关掉网页；网页问要不要清空回复时，选取消。**怎么都看不到、又还需要那些字的，先不要重新载入网页。** 用上修好的网页以后，点开对话和退出登录，要清空写好的字之前都会先问；重新载入还是会直接清掉。如果用自己的中继服务器打开手机网页，或者把远程服务单独装在 `~/.shifu/remote`，要先更新那里的网页，再重新载入；更新以前还是老样子。见 [0.4.38 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.38-preview.1)。
- **从 0.4.36 或更早的版本更新，更新前请看：在 Shifu 里写了还没发送的回复，请先发送，或逐条复制到备忘录之类的地方**，正在编辑的任务目标请先保存。更新会重启 Shifu，那些版本不会问，这些字就没有了。从 0.4.37 起，点「更新并重启」会先说出是哪些，下次打开时它们也在侧栏的一条通知里；暂存不了的话，更新前会告诉你。
- **从 0.4.34 或更早的版本更新，更新前请看：想留的电脑操作截图，请先复制到 `~/.shifu` 以外、你自己的文件夹。** 从 0.4.35 起，这些截图只保留 7 天，以前一直留着。更新后的第一次清理，会永久删除 `~/.shifu/computer/screenshots/` 里超过 7 天的截图；在原处改名或修改，不一定留得住。清理在电脑操作的后台进程启动时进行，这个进程一直开着的话每天再做一次；具体删哪些文件，见 [0.4.35 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1)。已经是 0.4.35 或更新的，这一点没有变化。
- **从 0.4.36 或更早的版本更新过来，侧栏不一样了。** 项目下面的每一行写出要不要你，12 小时内有变化的还写出上次说了什么；「在等你」分成「需要你」和「做完了」两组，见 [0.4.37 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.37-preview.1)。从 0.4.35 或更早的版本更新过来，「在等你」在左边的铃铛后面，提问看过以后会离开它，见 [0.4.36 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.36-preview.1)。
- 已知问题：手机网页上退出登录如果一直没有完成、输入框点不动，请重新载入网页。侧栏收起时给 Bot 改名，新名字不能用（比如太长）时没有提示，只是变回原来的名字。打开一个对话的时候，你要是已经去别的输入框里打字，键盘可能会被它拿走。
- 另外安装的 `shifu` 命令行（比如 `~/.cargo/bin/shifu`）不会跟着 App 更新，请用这一版的安装包重新装一次。0.4.35 到 0.4.38 的还能照常用，只是没有这一版的修复；更早的往某个对话写过东西以后，那个对话里没回答的 `shifu ask --you` 问题可能会消失。
- **从 0.4.34 或更早的版本更新，更新后请做：** 用远程连接的，在「远程连接」里停用再启用一次，新版本才会接手；用了「登录后启动」的，再勾选一次。Agent 在更新以前用 `shifu ask --you` 问的问题，还是会在它开始下一轮时、或你打开正在睡的那个对话时离开。跳过了几版的，还改了什么见[中间各版的说明](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md)。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，macOS 授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。从 0.4.19 起，Agent 要用电脑，还得先由你批准，Shifu 里的对话按任务批准；从更早的版本更新过来时，更新中一直开着的对话要重新启动或恢复一次，里面用 `shifu computer` 命令的 Agent 才能申请。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.38 预发布 · 2026-12-25

- **手机网页上写了还没发送的回复，不会再被直接清空。** 以前连接断开、正在重连时，再点开同一个对话，输入框里的字就没了，也不提示；从 0.4.0 起每一版都这样。现在会留着。点开别的对话、重新点开已经结束的对话，或者退出登录之前，如果还有没发送的字，会先问一句；正在退出登录时不能打字。**更新以后，请在手机上把网页重新载入一次**，载入前先把写好的发出去。如果用自己的中继服务器打开手机网页，或者把远程服务单独装在 `~/.shifu/remote`，那里的网页也要更新。
- 修复：点 Codex 回复里本地文件的标题，链接里带有这台 Mac 的主机名时，也能打开文件菜单了；以前点了没有反应。
- **从 0.4.36 或更早的版本更新，更新前请看：在 Shifu 里写了还没发送的回复，请先发送或复制**，正在编辑的任务目标请先保存。更新会重启 Shifu，那些版本不会问，这些字就没有了。从 0.4.37 起，点「更新并重启」会先说出是哪些，下次打开时它们也在侧栏的一条通知里。
- **从 0.4.34 或更早的版本更新，更新前请看：想留的电脑操作截图，请先复制到 `~/.shifu` 以外、你自己的文件夹。** 从 0.4.35 起，这些截图只保留 7 天，以前一直留着。更新后的第一次清理，会永久删除 `~/.shifu/computer/screenshots/` 里超过 7 天的截图；在原处改名或修改，不一定留得住。清理在电脑操作的后台进程启动时进行，这个进程一直开着的话每天再做一次；具体删哪些文件，见 [0.4.35 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1)。已经是 0.4.35 或更新的，这一点没有变化。
- **从 0.4.36 或更早的版本更新过来，侧栏不一样了。** 项目下面的每一行写出要不要你、上次说了什么；「在等你」分成「需要你」和「做完了」两组，见 [0.4.37 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.37-preview.1)。从 0.4.35 或更早的版本更新过来，「在等你」在左边的铃铛后面，提问看过以后会离开它，见 [0.4.36 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.36-preview.1)。
- 已知问题：侧栏收起时给 Bot 改名，新名字不能用（比如太长）时没有提示，只是变回原来的名字。打开一个对话的时候，你要是已经去别的输入框里打字，键盘可能会被它拿走。
- 另外安装的 `shifu` 命令行（比如 `~/.cargo/bin/shifu`）不会跟着 App 更新，请用这一版的安装包重新装一次。0.4.35 到 0.4.37 的还能照常用，只是没有这一版的修复；更早的往某个对话写过东西以后，那个对话里没回答的 `shifu ask --you` 问题可能会消失。
- **从 0.4.34 或更早的版本更新，更新后请做：** 用远程连接的，在「远程连接」里停用再启用一次，新版本才会接手；用了「登录后启动」的，再勾选一次。Agent 在更新以前用 `shifu ask --you` 问的问题，还是会在它开始下一轮时、或你打开正在睡的那个对话时离开。跳过了几版的，还改了什么见[中间各版的说明](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md)。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，macOS 授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。从 0.4.19 起，Agent 要用电脑，还得先由你批准，Shifu 里的对话按任务批准；从更早的版本更新过来时，更新中一直开着的对话要重新启动或恢复一次，里面用 `shifu computer` 命令的 Agent 才能申请。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.37 预发布 · 2026-12-25

- **更新前请看：在 Shifu 里写了还没发送的回复，请先发送或复制。** 更新会重启 Shifu，你现在用的版本不会问，这些字和没保存的任务目标就没有了。从这一版起，点「更新并重启」会先说出是哪些，不会直接装；不管 Shifu 是因为更新、⌘Q 还是意外退出而关闭，这些字下次打开时都在侧栏的一条通知里，不会自动发送。
- **从 0.4.34 或更早的版本更新，更新前请看：想留的电脑操作截图，请先复制到 `~/.shifu` 以外、你自己的文件夹。** 从 0.4.35 起，这些截图只保留 7 天，以前一直留着。更新后的第一次清理，会永久删除 `~/.shifu/computer/screenshots/` 里超过 7 天的截图；在原处改名或修改，不一定留得住。清理在电脑操作的后台进程启动时进行，这个进程一直开着的话每天再做一次；具体删哪些文件，见 [0.4.35 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1)。已经是 0.4.35 或更新的，这一点没有变化。
- **项目下面的每一行自己说清楚要不要你、上次说了什么。** 粗体的行，就是在「在等你」里的对话。12 小时内有过变化的有第二行，写它在问什么，或者上一次回复的开头；更早的只占一行，一屏能放下更多。收起的任务写出最需要你的那个对话，点一下打开的就是它（团队任务打开的是组长）；收起的项目写出有几个在等你。打开过的任务，不再因为打开别的任务而收起。目录、分支和状态改在鼠标停上去时显示。
- **「在等你」分成「需要你」和「做完了」两组，「全部标为已读」一下收走所有做完的。** 提问和等批准的不动。提问的答案按钮一直看得见；做完的那些，「继续」「回复…」和「稍后」在指针放上去时出现，刚出现的 0.6 秒里点下去仍是打开对话。按下去的时候，行不再从指针下滑走：指针在列表上时，处理完的一行先空着，新来的等指针离开再显示。点「回复…」，输入框就在这一行里打开，下面的行往下让。「停下…」没有了：「回复…」和「不…」里可以写你自己的话。
- **「在等你」里的提问能整句看到。** 以前只有两行，多数提问的最后几个字看不到；现在只有超过 160 个字的才省掉开头；和批准一起来的提问还是最多两行。做完的对话，从最后一行的开头显示（1000 个字以内），不再从半个词开始；更新前就做完的，要到下一轮才会变。
- 修复 0.4.36 的三个已知问题：把正在看的对话标为未读，Shifu 重启以后标记还在（更新前标的，这一次还可能丢）；「稍后」在 Mac 睡眠时到点的，唤醒后 15 秒内就回来；Claude 用提问工具问的、末尾没有问号的（比如“选一个分支”），不再当成做完的回复。
- 修复：这一轮被打断、或者还没说话就失败的，不再把上一轮的回复当成它说的话；更新时一直开着的 opencode 对话，重新启动以后才这样。看过的回复换成了新的一条，新的那条算没看过。点团队任务里的另一个对话，打开的就是它，以前可能打开组长。正在写一个任务的目标时去编辑另一个，或者在远程 Mac 上新建对话时又写了回复，那段字不再不见，会放进侧栏的一条通知。
- **从 0.4.35 或更早的版本更新过来：** 「在等你」在左边的铃铛后面；提问看过以后会离开它，更新前打开过、还没回答的会再列一次；团队模式和每日分析没在用的，不再摆出来。「外观」里有两个开关：一个管看过的提问离不离开，一个管团队模式和每日分析。更多见 [0.4.36 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.36-preview.1)。
- 已知问题：侧栏收起时给 Bot 改名，新名字不能用（比如太长）时没有提示，只是变回原来的名字。打开一个对话的时候，你要是已经去别的输入框里打字，键盘可能会被它拿走。
- 另外安装的 `shifu` 命令行（比如 `~/.cargo/bin/shifu`）不会跟着 App 更新，请用这一版的安装包重新装一次。0.4.35 和 0.4.36 的还能照常用，只是没有这一版的修复；更早的往某个对话写过东西以后，那个对话里没回答的 `shifu ask --you` 问题可能会消失。
- **从 0.4.34 或更早的版本更新，更新后请做：** 用远程连接的，在「远程连接」里停用再启用一次，新版本才会接手；用了「登录后启动」的，再勾选一次。Agent 在更新以前用 `shifu ask --you` 问的问题，还是会在它开始下一轮时、或你打开正在睡的那个对话时离开。跳过了几版的，还改了什么见[中间各版的说明](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md)。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，macOS 授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。从 0.4.19 起，Agent 要用电脑，还得先由你批准，Shifu 里的对话按任务批准；从更早的版本更新过来时，更新中一直开着的对话要重新启动或恢复一次，里面用 `shifu computer` 命令的 Agent 才能申请。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.36 预发布 · 2026-12-24

- **从 0.4.34 或更早的版本更新，更新前请看：想留的电脑操作截图，请先复制到 `~/.shifu` 以外、你自己的文件夹。** 从 0.4.35 起，这些截图只保留 7 天，以前一直留着。更新后的第一次清理，会永久删除 `~/.shifu/computer/screenshots/` 里超过 7 天的截图；在原处改名或修改，不一定留得住。清理在电脑操作的后台进程启动时进行，这个进程一直开着的话每天再做一次；具体删哪些文件，见 [0.4.35 的说明](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.35-preview.1)。已经是 0.4.35 的，这一点没有变化。
- **看过的提问会自己离开「在等你」。** 「外观」里的“看过的对话不再留在「在等你」里”现在默认打开（以前默认关），你自己关过的保持关着。开着时，提问在你打开它的对话以后就不再算数：Dock 角标、⌘J 和下一次的每天通知里马上没有它；列表里的那一行，等鼠标和键盘离开列表就消失，写了一半回复的留着。新的是：你正在那个对话里时来的提问，看过以后去别的对话，它也离开。没来得及看的照样留着：在你眼前连续不到 1.5 秒的，不管是你马上走了、窗口在后台，还是被「进度」、远程 Mac、「准备情况」这样的页面盖着。标为未读的和选了「稍后」的不算看过。等批准的留着，直到你回答，或者选「稍后」先放一放。
- 这个开关开着时，更新前打开过、还没回答的提问会再列一次，打开后就离开：旧版分不清你当时有没有看到它。
- **侧栏直接从项目开始。** 「在等你」搬到左边图标栏新的铃铛后面。铃铛显示有几个对话在等你，其中有等批准的就是琥珀色。点一下，侧栏换成「在等你」，再点一下回到项目；只有你点才会换。
- 进度、项目经理、每日分析和 Bot 现在是同一条图标栏里的图标，侧栏收起时也在：悬停看名字，除了进度，右键菜单都照旧。添加 Bot 改为点侧栏顶上的小动物（我的 Bot）。
- **没在用的团队模式和每日分析不再摆出来。** 「外观」里新的开关“显示团队模式和每日分析”打开后，「Shifu」菜单里的「团队模式…」、任务的模式选项、添加 Bot 里的每日分析就都回来。更新后，有任务在用团队模式、新任务默认用它，或者「我的 Bot」里有每日分析的（最后这条只对从 0.4.16 或更新的版本更新过来的有效），这个开关是开着的，其他情况是关着的。已经在用的照常用，也能关掉；什么都没删。0.4.17–0.4.20 里每个任务都是团队的做法；从这几版更新过来，任务会变成简单模式，想用回来就打开这个开关，再在任务的菜单里选「打开团队模式」。
- 修复：把正在看的对话标为未读以后，再把别的也标为未读，它的标记会丢。
- 修复：有几处清理只认名字的开头，或者把旧文件一律删掉，你自己放在 Shifu 文件夹里的东西可能被一起删：`~/.shifu/computer/backups/` 里名字以 `app-update-` 开头的文件夹；`~/.shifu/runtime/` 里名字以 `.tmp-` 开头的所有东西、没在用的其他版本的 Node.js，移除 Shifu 的 Node.js 时还有在用的那一版和 `npm-global` 的全部内容；`~/.shifu/computer/actions/` 里 14 天没改过的 `.jsonl` 文件，和它的 `shots` 文件夹里 14 天没改过的所有文件；停止电脑操作或收回授权时，`~/.shifu/computer/grants/` 里不是授权的 `.json` 文件也会被删掉或改动。安装或更新电脑操作的助手、浏览器工具时，还会先清空和 Shifu 临时文件夹同名的文件夹。现在这些清理都要多查几项才删，看起来不是 Shifu 自己的就留着。所以更新或移除 Shifu 自带的 Node.js 时，原来在用的那一版，装好以后里面有东西变过的，或者是更早的 Shifu 装的，会留在磁盘上。移除时，用它装的 Agent（带命令的 npm 包）一起删，`npm-global` 里的其他东西留着。两种情况都会告诉你留下了什么、在哪。
- 修复：仓库设了 `shifu.rules` 时的 `shifu workspace create`，还有 `shifu workspace merge`，遇到读不成文字的文件会当成空的，直接盖掉：前者是 `.git/info/exclude`，后者是 `CHANGELOG.md`。现在前者只在末尾加行；后者会停下来告诉你，它是链接时也一样。`changelog.d` 里是链接的说明留着不动，以前会把链接指向的文件内容写进 `CHANGELOG.md`。合并也不再盖掉被 git 忽略的文件：主工作区里有就停下来，集成工作区里有就跳过那个分支（main 上就有这个文件的，停下来）。集成工作区里还没提交的改动也会留着，以前有冲突或检查没过时会被撤掉：会盖掉它们的分支跳过；检查没过、又在该分支的文件里留下这样的改动时，合并停下来。每次都会说出是哪些文件。比 2.38 旧的 Git 事先分不清：集成工作区里有任何被 git 忽略的文件，就会停下来。
- 修复：Shifu 往 Kimi 的 `config.toml` 里加 hook 时会把整个文件重写一遍，你写的注释和排版就没了。现在只写或只改它自己的 hook。Shifu 第一次改之前的原文件在旁边，叫 `config.toml.before-shifu`；原来是空的或者还没有这个文件的，就没有。
- 修复：你在 Shifu 的 `agents` 文件夹里用别的名字留的对话文件副本，会被当成那个对话，关闭或恢复副本，动的是对话本身。现在不会动它，并给出提示。
- 修复：电脑操作的停止开关存放的文件坏了或不见了时，按「停止」再「恢复」，以前给过的授权可能又生效。现在之前的授权全部作废。
- 已知问题：你把正在看的对话标为未读以后，Shifu 一重启（更新也算）标记就不在了：在它上面停 1.5 秒、再去别的对话，提问就会离开列表。「稍后」在 Mac 睡眠时到点的，铃铛要等到有对话变化，或者你切回 Shifu 窗口，才把它算进去。侧栏收起时给 Bot 改名，新名字不能用（比如太长）时没有提示，只是变回原来的名字。Claude 让你选择、末尾又没有问号的（比如“选一个分支”），Shifu 会当成做完的回复，可能你还没看到，它就离开了列表。
- 另外安装的 `shifu` 命令行（比如 `~/.cargo/bin/shifu`）不会跟着 App 更新，请用这一版的安装包重新装一次。0.4.35 的还能照常用，只是没有这一版的修复；更早的往某个对话写过东西以后，那个对话里没回答的 `shifu ask --you` 问题可能会消失。
- **从 0.4.34 或更早的版本更新，更新后请做：** 用远程连接的，在「远程连接」里停用再启用一次，新版本才会接手；用了「登录后启动」的，再勾选一次。Agent 在更新以前用 `shifu ask --you` 问的问题，还是会在它开始下一轮时、或你打开正在睡的那个对话时离开。跳过了几版的，还改了什么见[中间各版的说明](https://github.com/Nalu-Lab/shifu/blob/main/docs/UPDATES.md)。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，macOS 授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。从 0.4.19 起，Agent 要用电脑，还得先由你批准，Shifu 里的对话按任务批准；从更早的版本更新过来时，更新中一直开着的对话要重新启动或恢复一次，里面用 `shifu computer` 命令的 Agent 才能申请。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.35 预发布 · 2026-12-23

- **更新前请看：电脑操作的截图现在只保留 7 天，以前一直留着。** 更新后的第一次清理，会永久删除 `~/.shifu/computer/screenshots/` 里超过 7 天的截图。想留的请先复制到别的文件夹；在原处改名或修改，不一定留得住。清理在电脑操作的后台进程启动时进行，这个进程一直开着的话，每天再做一次。它只删文件名是 Shifu 截图格式、而且最后修改在文件名里的时间之后 1 秒以内的文件。设置了 `SHIFU_COMPUTER_HOME` 时完全不清理。
- **更新后请做：用远程连接的，在「远程连接」里停用再启用一次**，新版本才会接手；用了「登录后启动」的，再勾选一次。这修好了从另一台 Mac 在这台 Mac 上新开的对话（远程连接里的新建，或 `shifu remote new`）：这台没有单独安装 `shifu`、或装的版本太旧时，对话一开就结束；现在用 Shifu.app 自带的那个启动。
- 修复：拖动窗口边缘时，Shifu 可能卡住好几秒，窗口边上留出一条空白，因为每挪一步，每个打开的对话都要重画一遍。现在拖动时终端先保持原来的大小，松开或停住后再一次调整到位。被别的标签挡住的终端完全不再绘制，切换过去的第一刻就是最新内容。以下是在接了真实终端的测试页面里量的，还没有在安装好的 App 里量过：开着八个对话拖动 120 步，只告诉终端 8 次新大小，以前是 880 次。
- Agent 用 `shifu ask --you` 问你的问题现在会一直留着，直到你回答、你自己在那个对话里说了话、Agent 撤回它或又问了新的，或者对话结束。以前只要有别的事让 Agent 开始下一轮（比如后台任务做完），问题就不声不响地没了。Agent 在干活时，问题照样显示，这时的答复会排队送进去。等批准或 Agent 自己的菜单开着时，只显示那个；处理完，问题和你写了一半的答复再回来。这对 Claude 和 Codex 的对话有效；要是 Agent 的沙盒让 Shifu 认不出是哪个对话在问，问题还是会在下一轮开始时离开。Kimi、Qwen 和 CodeBuddy 的问题，别的对话发来消息时仍会离开；其他 Agent 的问题，下一轮开始时仍会离开。需要同时更新 App 和 `shifu` 命令行；更新以前就问了的问题，还是会在 Agent 开始下一轮时、或你打开正在睡的那个对话时离开。
- 「在等你」里打开过、还没回答的提问和等批准的，不再变淡，也不再往下挪。不想再看到打开过的提问，可以在「外观」勾选「看过的对话不再留在「在等你」里」（默认关）：提问在你打开它的对话以后离开列表、Dock 角标、⌘J 和每天的通知，对话有了新的提问再出现。它在侧栏里自己那一行仍显示在等回答，等批准的始终留着。
- 「稍后」菜单里，已经停下、没有问你什么的一轮多了**做完了，让它歇着**：这个等待就此结束，对话离开列表、Dock 角标和 ⌘J，`shifu status` 也把它列为空闲。不给 Agent 发任何东西，下一轮结束时照常显示。「在等你」里写了一半的回复，不再因为那一行要离开列表而丢掉。需要同时更新 App 和 `shifu` 命令行。
- Claude 的一轮因为额度用完、登录失效或服务器过载停下时，现在会带着那条报错进入「在等你」，并发通知。以前对话一直显示「运行中」，直到你打开它。需要 Claude Code 2.1.78 或更新版本，对更新后新开或重新启动的对话生效。
- 修复：Claude 闲置时自己压缩过上下文的对话，在答完下一轮之前不会睡，一键回复和 `shifu ask --you` 问题的按钮也不见了。需要同时更新 App 和 `shifu` 命令行。
- 修复：在侧栏、标签、团队栏、「在等你」和电脑操作面板上点一下，有时没有反应，要再点一次。原因是按下和松开之间列表正好更新，这次点击就丢了。
- 右上角一直有「电脑操作」按钮，没有打开任务、或在看「进度」页时也在；答完最后一个申请，它不再消失。面板里还能看到你批准过和拒绝过什么，带时间，列的是记录里最近的两天。双击「批准」或「拒绝」只答一个申请；双击「停止」，第二下不会再恢复电脑操作。
- 新命令 `shifu end <对话名>`：结束应用里的一个对话并把它移出任务，这样 Agent 可以关掉不再需要的帮手。Agent 只能结束同一个任务里的对话；你在自己的终端里可以结束任何一个。对方在干活、在等你批准或回答、有还没到期的电脑操作授权、自己的输入框里有没发出的文字、有还没送到的消息，或有它的 Agent 报告过的后台工作时，命令会拒绝并说明原因，什么都不动。你在 Shifu 窗口里给它写了一半的回复不算在内，会留着。Claude 和 Codex 以外的 Agent 还在运行时也会拒绝，因为 Shifu 读不了它的输入框，请在应用里结束。你正开着那个对话，不会拦住它。会话记录和文件夹都不删。结束的对话，名字一天之内不给新对话。
- 新命令 `shifu task rename <任务ID> <新名称>`：给侧栏里的任务改名。需要同时更新 App 和 `shifu` 命令行。
- Agent 用 `shifu move` 把另一个分屏里正显示的对话移到别的任务时，键盘留在原处。
- 修复：「检查更新…」失败时，会丢掉前一次检查已经查到的新版本。
- 窗口现在大约每秒、或每 64 KiB，确认一次收到的终端输出，不再每收到一次就确认一次。在一个只接收输出、什么都不画的测试页面里，每秒 40 次输出时，页面进程占一个核心的比例从 2.7% 降到 1.5%；安装好的 App 还没有量过。
- 上面有几项需要同时更新 `shifu` 命令行：Shifu.app 自带的那个会跟着 App 一起更新；另外安装的（比如 `~/.cargo/bin/shifu`）不会，请用这一版的安装包重新装一次。已知问题：旧的命令往某个对话写过东西以后（比如 `shifu tell`），那个对话里没回答的 `shifu ask --you` 问题会消失。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.34 预发布 · 2026-12-22

- 这一版同时带来 0.4.33 本来要带的改动：0.4.33 已经构建出来但从未发布，没有人收到过它。它的两项改动（更新卡马上出现并写着「正在检查更新…」，以及需要单独授权的 `shifu computer zoom --menubar`）见下面 0.4.33 一节，都包含在这一版里。在这一版之前，大家收到的最新版本是 0.4.32。
- 闲置睡眠更谨慎了。还有事要做的 Claude 对话不再被睡掉：一轮结束时 Claude 报告还有后台任务在跑（后台命令、子 Agent、监视），或者排了定时唤醒（`/loop`、`ScheduleWakeup`、`CronCreate`），这个对话就保持醒着。以前它会被关掉，定时唤醒和后台任务跟着丢失。手里有电脑操作授权（已批准、没到期、没收回）的对话也不会被睡掉：叫醒它就是重新启动，授权会随原来那次启动一起失效。对话被重新启动（重启、恢复）时原来的授权还没到期，Agent 收到的说明会写明授权是因为对话重新启动而结束的，请它重新申请，不再只说「没有有效的授权」。需要同时更新 App 和 `shifu` 命令行。
- 闲置睡眠没让睡的对话不再一直醒着：过一小时 Shifu 会再试一次（对话有了新动静时照旧马上再试），所以电脑操作授权到期以后，它还是会睡。因为后台任务或定时唤醒没睡的对话，要等 Claude 在某一轮结束时报告已经没有这些了，才会再睡。Shifu 在自己的目录里记下每次睡着、叫醒和没让睡，连同原因（`sleep.log`，只留最近 500 行，不记消息内容）；`shifu status` 会在等你回复的对话下面写出它为什么没睡（`--json` 里是 `kept_awake`）。需要同时更新 App 和 `shifu` 命令行。
- Agent 干活时和窗口开着时，Shifu 更省 CPU。什么都没改的工具调用不再重写对话记录，也不再把整个对话列表重新发给窗口。Codex 用量最多每 15 秒看一次（以前每 3 秒），也不再逐个查看 Codex 压缩存档的旧记录；数字不变，最多晚 15 秒更新。窗口开着、什么都没变时，对话监视不再每半秒启动一次 tmux、重读每份对话记录、重扫已结束对话的收件箱；状态变化和消息送达照旧在半秒内出现，只有终端标题改了而别的都没变时，侧栏的标题最多晚 2 秒更新。窗口不在全屏时，不再每秒七次去看它是不是全屏，而是窗口大小一变就看，另外每 2 秒补看一次。右下角内存一栏每 5 秒的统计，改为在 App 里直接读系统的进程表、只问一次 tmux，不再每次启动 `ps`、`pgrep` 和三次 `tmux`；刷新频率和显示的数字都和以前一样。正在运行的 App 里实际省下多少 CPU，还没有测过。对话记录、对话列表和 Codex 用量这几项需要同时更新 App 和 `shifu` 命令行，其余只需要更新 App。
- Agent 申请电脑操作授权时可以一次等到答复：`shifu computer request … --wait` 照常提出申请，然后等你在 Shifu 桌面应用里批准或拒绝。批准时直接返回授权，拒绝时返回 `grant_denied`；默认最多等 30 分钟，`--timeout` 可改（最长 24h），到时返回 `grant_wait_timeout`，申请仍然有效（申请本身有效 24 小时，过期的返回 `grant_request_expired`）。你按下停止（Stop）时，正在等的申请立即返回 `computer_stopped`；停止期间用 `--wait` 申请会直接被拒绝，不出卡片；两种情况都告诉 Agent 等你恢复电脑操作后再申请。不加 `--wait` 时和以前一样。
- Computer Use 说清楚了三件事。屏幕锁着时，读取和动作直接返回 `screen_locked`（什么都没读、没发出，等本人解锁再试），不再报成 `window_not_found`；被拒的动作、前台读取和菜单栏拍摄在桌面应用的电脑操作面板里记为「被拒」，`shifu computer doctor` 也会报告屏幕是否锁着。真正锁屏的情况还没有实际试过。`shifu computer <子命令> --help`（或 `-h`）打印这个子命令的用法，不需要授权，也不启动辅助程序（`resume` 和 `perform-secondary-action` 显示总的用法）。操作记录在「未核对」旁边记下辅助程序给的原因（如 `suspected_noop`、`synthetic_input`、`value_mismatch`），仍然不记输入的文字和读回的值。
- 用 `shifu ask --you` 问过你的 Agent 现在可以把问题撤回：`shifu ask --you --withdraw <编号> [原因]`。只有提问的那个对话能撤回，已经答过的不能撤回；在 Shifu 终端对话里（比如在里面手动启动的 Agent）也能撤回。撤回后问题不再出现在「在等你」和 `shifu status` 里，`shifu record` 和任务记录里多一条「撤回」，带上原因；之后再用 `shifu reply` 回答这个编号，会说明它已撤回，答复不会送出。已知问题：如果问题是在一轮之外（静默停下之后）撤回的，那一行可能还显示这个问题和快捷回复按钮，直到新的一轮开始。需要同时更新 App 和 `shifu` 命令行：命令行是旧的，`--withdraw` 会变成提出一个新问题。
- 在「我的 Bot」的对话里用 `shifu move --task <ID>`（不写名字）就能把当前标签移到普通任务，原对话继续运行，Bot 入口和其他对话保留。
- 已知问题：从 0.4.32 更新后，更新前就在运行的 Computer Use 辅助程序还不认菜单栏授权，直到你运行 `shifu computer stop`，或它闲置满 5 分钟。这期间不会拍到任何东西。
- 已知问题：更新时已经停在那里的 Claude 对话，要从它的下一轮起才会因后台任务和定时唤醒保持醒着；在那之前，闲置睡眠仍可能像以前一样把它关掉。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.33 预发布 · 2026-12-20

- 点左侧工具栏的更新图标（还没有更新卡时）或 Shifu → 检查更新…，更新卡马上出现，写着「正在检查更新…」，不再等更新源回答才有反应。检查期间可以收起、再打开，再点一次不会重新检查。结果出来后就在同一张卡里换成新版本、「已是最新版本」或出错信息；出错时有「再试一次」。更新源 30 秒内没有回应也算出错，卡不会一直停在「正在检查更新…」（只限检查，下载不受这个限制）。检查期间收起的卡，结果出来后仍是收起的；下载中的进度不会被盖掉。启动后的自动检查照旧不出声。
- Agent 现在可以看菜单栏了：`shifu computer zoom --menubar [--display ID]` 只拍一块显示器最上面的菜单栏这一条（默认主显示器）：屏幕上这一条里有什么都会拍到，包括时钟、通知提示、各个 App 的菜单栏图标，以及伸进这一条的窗口的顶边；拍不到这一条以下的内容，也不拍整屏。它需要单独的授权：Agent 用 `shifu computer request --menubar --reason …` 申请，Shifu 里的批准卡片会写明这一条能看到什么；授权里没有这一项时返回 `grant_scope`（完全没有授权时返回 `grant_required`）。拍失败或拍出来是空白时直接报错，不会返回一张空图；每次拍摄都记在操作记录里。Computer Use 对所有截图都排除的 App（密码管理器、Shifu 自己）的窗口不会拍进去，但它们的图标若由别的进程画出来（较新的 macOS 把很多图标放在控制中心里），仍可能出现。在真实屏幕上（macOS 27.3，一块显示器）它拍到了状态图标、时钟和各个 App 的菜单；带刘海的屏幕、自动隐藏的菜单栏和第二块显示器还没有核对过。需要同时更新 App 和 `shifu` 命令行。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.32 预发布 · 2026-12-18

- 切换到别的任务再回来，或者重开 Shifu 之后，从同一个对话再打开文件预览，会放进旁边已经开着的预览组，不再把对话又切成上下两半、只剩一半高度。0.4.31 及更早版本留下的预览组认不出来，更新后关掉一次即可。
- 在侧栏里点东西，侧栏不再自己滚走：点「在等你」里的一行或它的「打开」、点任务或对话那一行，对话照样在右边打开、它的任务照样标成当前，但侧栏停在你原来看的地方，不再滑到那个任务的行。从侧栏以外换任务时（⌘J、点通知、搜索里打开对话）还是会把那一行滑进视野，除非你两秒内刚滚过侧栏。
- 「在等你」每行的标题现在独占第一行：Agent 的标记和多久以前挪到下面那一行，紧挨在「稍后」前面，默认宽度的侧栏能看到约 30 个字母的标题，而不是 18 个左右；行不会因此变高。挪下去会让那一行多出一行时（按钮已经排满），或者一行里没有「稍后」时，标记和时间照旧留在标题旁边。
- 在 Codex 回复里单击一个它还没记下的文件标题，Codex 还在写这段回复时就点（长回复要在标题出现后好几秒才记进记录），这一下不再交给 Codex 用它自己的阅读器打开：Shifu 的菜单先说明「Codex 还在写这段回复」，等回复记进记录，就在原处换成文件菜单；标题原来链接到网页时给「打开链接」，回复结束后仍认不出是哪个文件时，菜单会直接说明。等待时滚动、打字或点别处会取消这一下，这一下之后也不会再交给 Codex（滚动和打字本身照常发给 Codex）。按住不放、拖动或双击标题，仍和以前一样交给 Codex。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.31 预发布 · 2026-12-18

- 侧栏默认隐藏待签收任务，重启后也不会再列出历史签收。需要时可在「外观」勾选「在侧栏显示待签收任务」。审批和提问照常显示。
- 「在等你」更好用了：「稍后」从标题那一行移到答复按钮和「回复…」那一行的末尾，标题不再被截成十来个字（标题那一行仍有 Agent 的标记和多久以前）；侧栏滚动时，刚打开「稍后」就选「1 小时后」不会再被误拒成「列表刚刚变了」，真被拒时菜单收起，说明看得见。在「外观」打开「在侧栏显示待签收任务」后，等你签字的任务每个只占一行（侧栏很窄时两行；任务、谁签的和检查了什么、多久以前、「打开」），最新的在前，超过 3 个时只列 3 个并给「显示全部」；签字命令在这组上面只说一次，悬停一行可看这个任务自己的命令。按选项答复后，其他选项和「其他答复…」明显变灰、选中的那个打勾，发送失败时恢复。
- 在 Codex 回复里点击加粗、斜体或带代码的文件标题，可以在菜单中选择其他应用。空间足够时，视频、PDF、网页和其他预览会在对话旁边打开。
- 在 Codex 回复里点文件标题，回复刚出现、Codex 还没把它记进记录时就点，这一下最多等 0.3 秒让 Codex 记下这段回复，记下了就照常弹出 Shifu 的文件菜单。Codex 记得比这更晚时（比如它还在写一段长回复），这一下仍交给 Codex，用它自己的阅读器打开（#494）。点了标题又马上点别处（侧栏、另一个标签）时，这一下也不再交给 Codex，也不会在你去的地方弹出菜单；点的是其他带下划线的文字时，键盘不会再被拉回对话。
- `shifu sign help`（以及检查内容只有 help 或 usage 一个词时）现在打印用法，不再记下一条内容为「help」的签字；`shifu sign -h`、`--help` 照旧打印用法。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.30 预发布 · 2026-12-16

- 「在等你」的每一行有了「稍后」：可推迟到 1 小时后、今晚（18:00）或明早（09:00）。推迟的等待在那之前离开列表、Dock 角标和 ⌘J，到时间回来、算没看过；同一个对话有了新的等待会马上显示。推迟记在 Shifu 的目录里，`shifu status` 把它列在「稍后再说」下，`shifu jump` 跳过它。等你签字的任务也只读地列在「在等你」末尾，「打开」切到任务，签字仍在你自己的终端里用 `shifu sign --master`。
- 每天 09:00（那时 Shifu 没开，就是当天 09:00 后它第一次运行时）一条通知：「N 件等了超过一天」，只算「在等你」里等了超过 24 小时的；推迟的等待和等你签字的任务不算，一件都没有就不发。点它打开最老的那件，和 ⌘J 一样。发过的日子记在 Shifu 的目录里，重启或开第二个窗口当天不会再发。每件等待的第一条通知照旧。
- Codex 用 `shifu ask --you` 问你、问完不再说话就结束这一轮时，`shifu reply` 和 App 里的答复按钮以前都会以 `stale_wait` 拒绝，问题答不了；现在这一轮等的就是这个问题，可以照常回答。0.4.29 里列出的已知问题就此解决。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.29 预发布 · 2026-12-16

- 「在等你」里 Claude 和 Codex 已结束的一轮多了「好，就这么做」和「继续」，一点即发，只发给这一轮；如果已经换到新的一轮，什么都不发并在这一行说明。「不…」和「停下…」会打开回复框并填好开头，补上原因才能发送。
- 「在等你」和「去回答」打开的抽屉上方会显示 Agent 用 `shifu ask --you` 问你的问题：每个选项一个按钮（最多四个，太长的截断、悬停看全文）、「其他答复…」输入框和「打开」。一点只回答这个问题；如果已经答过或这一轮已经变了，什么都不发，这一行会说明，并且仍留在列表里。只有 Claude 和 Codex 的问题有按钮（Codex 见下面的已知问题），其他只显示问题和「打开」。
- 一点即发的回答只会发给按下时指针下的那个对话：按下的那一刻或刚按下之前，「在等你」列表在指针下变了，这一下什么都不发，那一行会说明「列表刚刚变了，没有发送」，等列表停稳再点即可。用 Space、Enter 按焦点所在的按钮时，回答的是按下那一刻这个按钮所在的问题。「去回答」抽屉里用数字键或空格回答选择题后，抽屉会像按 Enter 回答时一样自动关上；在选择题的输入框里打字时打出的数字和空格不算。
- 新建的任务默认关掉「自动汇报」，要时在团队栏上按任务打开；以前建的任务保持原来的设置。关着时，新对话加入任务不再提醒组长，组长也就不会主动给它派活；组长和组员开工时被告知的话也跟着这个开关走。
- 用「回答」在抽屉里打开的对话，只有你在抽屉里答了之后（文字提问要按回车发出，审批按键或点选即可）抽屉才自动关上；打了草稿又删掉、点「回到最新」都不算回答；用抽屉上方的选项或「其他」、或「在等你」里的一键回复答了同一个等待，也算答过。正在「其他」里打字时有汇报送进来，抽屉、草稿和键盘都不动。以前组长用 `shifu tell` 发来的消息或别的对话的汇报送进它时，抽屉也会关上，画面跳回组长，键盘也跟着走。
- 已知问题（#459）：Codex 对话用 `shifu ask --you` 提的问题，目前无法通过 Shifu 回答（`shifu reply` 和按钮都会当作已过期而拒绝）。请直接在 Codex 对话里输入答案。Claude 的问题不受影响。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.28 预发布 · 2026-12-16

- Agent 可以用 `shifu ask --you --option 是 --option 否 <问题>` 记下一个问你的封闭问题，然后结束这一轮；`shifu status` 显示问题和选项。你用 `shifu reply <编号> <答复>` 回答 Claude 或 Codex，先到的答复生效，发送前检查当前等待；等待变了就取消；只有原问题还在等你回答时，才能重新回答。睡着的对话会先被叫醒。其他 Agent 请在原对话终端里回答。Shifu 对话里的 Agent 不能替你答，`shifu record` 会记录「问你」和「你回答」。Claude、Codex 和 Kimi 的开工提示会介绍这个用法。
- 可以在侧栏「在等你」里直接给 Claude 和 Codex 的普通对话输入简短回复。问题或会话变化时会停止发送，重复提交同一条回复不会再发一次。权限请求和选项题仍需打开对话处理。
- 点对话标签的 × 可以选择结束并移除对话，或只收起标签页让对话继续运行。结束前有 5 秒可以撤销。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.27 预发布 · 2026-12-15

- 权限选「免确认（全权）」时，新开和恢复的 Codex 不再为 Shifu 的状态 hooks 弹「Hooks need review」（Shifu 换了位置或 hook 命令变了之后也不再问）：Shifu 只为这次对话告诉 Codex 这七个 hook 已信任，不写进 Codex 的配置。你自己的和项目里的 hooks 仍会让你检查；选「用 Agent 自己的设置」时一切照旧。
- 首次引导的「项目」也列出 Claude Code 和 Codex 自己记录过的工作文件夹（如 ~/Desktop/Workspace 下的项目），按最近使用排序；只读这些记录里的路径和时间。桌面、文稿、下载里的照记录列出并标明「Claude Code 用过」，不去打开看，所以不会让 macOS 弹窗；点「查找桌面…」后才核对。
- `shifu status` 给每个在等你的对话标上这次等待的种类（批准、提问工具、问了问题的回复、做完的回复）和一个编号：编号每次新等待都换，同一秒里的两次也不一样，对话名被重用也不会撞上旧的；`shifu status --json` 还带上所在任务最新的签字状态。这是「一键回答」决策队列的第一步，以后的按钮靠这个编号只回答还在屏幕上的那次等待。界面没有变化。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.26 预发布 · 2026-12-14

- 把超过 100 MB 的文件（比如 224 MB 的录像）拖进对话，现在会粘贴它在本机的真实路径，不再只报「超过上限」；文件不复制、不上传，侧边栏底部会说明。找不到路径时，提示会告诉你在 Finder 里选中文件，按 Option-Command-C 拷贝路径再粘贴。100 MB 以内的文件照旧复制。
- 语音输入或输入法还在输入时，临时文字会在终端宽度内从光标所在列起折行，不再伸出终端右边；在最后一行输入时也一直看得见。确认后的文字和平时打字不变。
- 「你不在时」的新消息计数随任务数变慢得少多了：80 个任务、24,000 个收件箱文件时，一次计数从约 35 秒降到约 0.7 秒，显示的数字和以前一样。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.25 预发布 · 2026-12-14

- 在 Shifu 菜单中选「检查文件夹权限」，可分别测试应用和后台终端能否读写桌面、文稿或下载文件夹，不会中断对话。
- 右键点击 Claude Code 对话，即可记住或忘记允许读取的目录。新建和恢复的对话按工作目录使用这些规则，写入和命令确认不变。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.24 预发布 · 2026-12-13

- 「在等你」：等批准或在问你的对话，打开看过后不再从列表里消失，而是变淡留在原来的分组里（排在没看过的后面），直到你批准或回答；只答完、没问问题的回复，打开后照旧离开列表。⌘J 跳到当前这个之后的下一条，没看过的优先，到底再从头；Dock 上的数字和列表的条数始终一致，变淡的也算。菜单项改名为「跳到下一个在等你的 agent」。第一次启动时已经在问你的对话不算看过，不会变淡。只需更新 App。
- 侧栏收起时，左侧工具栏的侧栏按钮右上角会显示一个小数字：有几个对话在等你，和 Dock 图标上的数字一样；没有在等的就不显示。按钮的提示也会说「显示侧栏 — 3 个在等你」。
- 侧栏会把当前任务滚到看得见的地方：从侧栏、⌘J、通知、`shifu` 命令行或搜索换到另一个任务时，它那一行如果在视野外会滑进来；已经看得见就不动，平常的刷新不动，你自己刚滚过侧栏的两秒内也不动。任务名不再先被切掉：第一行右边只留时间（「7 分钟」），状态挪到第二行开头（「运行中 · 登录 bug」），侧栏最窄时也能看到几个字，而不是「U…」；第二行的对话标题跟任务名差不多时就不再重复。只需更新 App。
- 对话标签上的 × 现在一点就收起标签，对话继续运行，右下角「撤销」可以放回；不再弹出带红色「结束」的菜单。要结束对话，右键标签或侧栏里那一行，选「结束」。已退出对话的提示改为：点开会自动恢复，没接回的话点终端上方横条里的「恢复会话」或「重试」（原来提到的右键「恢复会话」并不存在）。只需更新 App。
- Agent 可以查看自己所在的侧栏任务、在指定目录下建任务、启动或移动对话，工作目录可以单独选择。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.23 预发布 · 2026-12-12

- 对话的右键菜单（标签和侧栏行都有）多了「重启」：一步结束这个对话的 agent 进程，再在同一个标签里接回同一个对话，名字、任务、位置和组长都不变；更新 Claude、Codex 或 Shifu 之后，用它让对话跑上新装的版本，不用再先结束、再恢复。只给能凭存下的会话 ID 原样接回的对话（Claude、Codex 等）；还在干活的对话要点两下确认。输入框里没发出的字会丢失。已退出或睡着的对话照旧点开即恢复。需要更新 App。
- 「我的 Bot」里的 Bot 右键多了「重命名」：直接在侧栏里改名，回车确认，Esc 取消，和改对话名一样；职责和外观不变，名字仍是 1–24 个字。项目经理和每日分析的名字跟随 App 语言，不能改。需要更新 App。
- 离开一阵回来，能看到任务里发生了什么：侧栏的任务行显示你上次看它之后记录里多了几条；打开任务（或回到 Shifu 窗口）时，团队栏下面一行列出最新的几条，打回、汇报、签字排在前面，「记录」看全部，× 关掉。第一次看到的任务不算新的。
- 在对话里点开图片链接（PNG、JPG、GIF、WebP、SVG），图片在这段对话旁边打开，对话仍然看得见：够宽时放右边，窄时放下面，太小才作为标签页。只有这段对话让出位置，其他对话的宽度不变，关掉图片后空间还给它；之后再点开的图片放进同一个图片区。
- 任务列表在应用外被改动后（另一个 Shifu 命令或某个对话改了任务文件），侧栏会在半秒内跟上，不用重启应用。以前侧栏一直显示旧的分组，直到重开 Shifu。
- 修复：团队模式的任务里，对提了问题或答完一轮的对话点「去回答」，抽屉打开约三秒后会自己关上；现在一直开着，直到你的回答让它继续干活。状态栏「远程」里的远程 Mac 弹窗和主机设置弹窗现在完整地开在状态栏上方，以前只在窗口底部露出约 30 像素高的一条。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.22 预发布 · 2026-12-09

- 体积不到原来的一半：App 装好后 28.8 MB，以前 68.4 MB；下载包 21.8 MB，以前 49.4 MB；在 App 里更新时下载 15.5 MB，以前 42.9 MB。这些是在这一版签名之前的构建上测的，正式包可能略有出入。来自下面两项改动。
- 画像更小：288 张猫咪画像改存为有损 WebP，尺寸按它们在屏幕上最大的显示大小（Retina 两倍、侧栏文字 150%）存放，从 29.3 MB 降到 4.5 MB，看起来和以前一样。只需更新 App。
- 程序更小：App、远程中继和 `shifu` 命令行改为去掉符号表、整体链接优化（LTO）后再发布。单独测量：App 程序 52.4 → 42.0 MB，中继 7.4 → 4.1 MB，命令行 4.4 → 3.2 MB。上面的画像存在 App 程序里，这几个数字不含画像那项改动。功能不变。
- 在后台时更省 CPU：窗口还看得见、但键盘在别的应用或窗口时，顶栏的猫和运行中的转圈停在当时那一帧，回到前台接着动；等批准的琥珀色脉冲和 Computer Use 的光球照常动，方便你在别的应用里留意。窗口被隐藏时（完全被挡住、最小化、在别的桌面，或 App 被隐藏），和以前一样全部停下。等批准的脉冲改成交给合成器画，样子不变，但有对话等你批准时，不再让窗口每秒重算 60 次样式。只需更新 App。
- 后台少起很多进程：侧栏里文件夹旁的分支名直接读仓库里的 `.git/HEAD`，不再每 5 秒为每个文件夹启动一次 `git`；20 个对话分在 8 个文件夹时，每分钟少启动 96 次 `git`。只有少见的仓库布局还交给 git。显示的分支和以前一样，唯一的例外：仓库配置里有 git 不接受的值时，git 会报错，以前侧栏不显示分支，现在显示 HEAD 指向的分支。只需更新 App。
- 窗口被隐藏时（完全被挡住、最小化、在别的桌面，或 App 被隐藏），用量查得更少：每个装了的 CLI 改成每 30 分钟问一次额度，以前是每 5 分钟。Kimi 仍是 5 分钟：Kimi Code 停下后它的登录很快过期，错过的那次补不回来。其他只有窗口才显示的东西也读得更慢：Shifu 从本地文件读的用量（如 Codex 会话、Qwen 和 CodeBuddy）、全屏状态和电脑操作记录。窗口只是部分在别的窗口后面时算作看得见，节奏照旧：每个 CLI 每 5 分钟一次，Shifu 在前台时每分钟一次。窗口重新露出来时，这些都立刻重读一次。各 CLI 是例外：上次查询超过 5 分钟才马上再问，窗口回到前台并拿到键盘时超过 1 分钟就再问；新数字回来前，超过 10 分钟的数字照旧标「旧数据」。需要你的通知、对话之间的消息和汇报、电脑操作的停止开关照常及时。只需更新 App。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.21 预发布 · 2026-12-08

- 两种模式：简单和团队。更新后每个任务都是简单模式，和 0.4.17 以前一样：没有组长，没有团队栏，交出去的事不会自动汇报回来，任务里每个对话都开成标签页，侧栏里的任务不再收成一行，对话开工时也不再被告知谁是组长。`shifu tell`、`ask`、`read`、`status` 照常能手动用。团队模式就是 0.4.17 起的做法：一个组长，其他对话向它汇报，上方一条团队栏，做完自动汇报，其他对话在组长旁的抽屉里打开。更新后第一次打开，右下角会出一张「新功能：团队模式」卡片（不抢焦点），先列出有几个对话的任务，组长照原来的，点「打开团队模式」就恢复；也可以勾「所有任务，以及以后新建的任务」。以后想打开：右键任务选「打开团队模式」，或 Shifu 菜单「团队模式…」；新建任务窗口里的「模式（新任务）」决定以后新建的任务用哪种模式。组长和顺序都还存着，打开后照旧。项目经理、每日分析和我的 Bot 一直是简单模式。团队任务的右键菜单里有「选组长…」。新装的第一屏可选简单或团队（默认简单），选团队时选的 Agent 就是组长。需要同时更新 App 和 `shifu` 命令行。
- 对话栏不再把标签页重复列一遍：一个任务里已经开了标签页的对话，只在标签页上切换，对话栏只列还没开标签页的对话（组长在前），所以每个对话在窗口里只有一个入口，两排也不会顺序对不上。组长的标签页上标着"组长"，等你批准或回答的对话名字加粗，标签页的提示写着它的状态和持续多久；鼠标停在（或用方向键移到）后面的标签页上，也能像对话栏一样预览它最近的输出。点一个标签页（包括前面那个）就像以前点对话栏：键盘回到它的终端，抽屉开着会收起，它等你的事从"等你"里拿掉。"自动汇报"和"只留组长"照旧在对话栏里。只需更新 App。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.20 预发布 · 2026-12-08

- 侧栏的右边缘更好拖了：鼠标移到侧栏和终端之间的分隔线上，指针变成左右箭头，停一下会亮出一条细线；按住左右拖动，侧栏宽度逐像素跟着变，范围仍是 180 到 520 像素，松手后记住，Shifu →「外观…」里的「侧栏宽度」显示的就是拖出来的数值，− / + 从这个数值起每次 20 像素。双击分隔线恢复默认宽度。拖动过程中终端先保持原来的大小，松手后才重新排版一次，Claude、Codex 不会在拖动中反复重画。分隔线也能用键盘操作：Tab 到它上面后，← / → 每次调 20 像素，Home、End 到最窄、最宽。侧栏隐藏时没有分隔线。只需更新 App。
- 电脑操作说明（docs/COMPUTER-USE.md）改为英文。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.19 预发布 · 2026-12-07

- 电脑操作改为按任务授权，这是不兼容的变化：没有授权的 Agent 连应用列表、窗口标题和截图都拿不到，所有读取和操作都返回 `grant_required`（只剩 `guide`、`capabilities`、`doctor`、`stop-all`、`resume`、`request`、`revoke`）。Agent 先运行 `shifu computer request --app <bundle-id>[,…] --reason <为什么> [--foreground] [--for 2h]` 申请，告诉你在等批准；你在 Shifu 桌面应用「电脑操作…」面板里看到申请卡片（哪个对话、哪些应用、要不要前台、多久、理由），点批准或拒绝。批准后它只能读取和操作这些应用，前台操作要申请时说明；到期（默认 2 小时，最长 24 小时）、`shifu computer revoke` 或按停止都会收回授权，停止后恢复也要重新申请。整屏截图和整屏放大随之打开，只拍授权应用的窗口。需要同时更新 App、`shifu` 命令行和 Shifu Computer Use 辅助程序。
- `shifu computer permissions` 打开权限窗口前先由 macOS 确认本人（触控 ID 或密码）；在 Agent 对话里运行会在弹窗之前被拒绝。「准备情况」里的「授权」按钮照常可用，也会先弹出确认。
- 授权绑定 Shifu 启动 Agent 时给它的启动令牌，而不是对话名：别的进程用同样的名字也用不了。这一版之前启动的对话下次启动或恢复时拿到令牌，在此之前申请会返回 `grant_needs_launch_token`。授权只在批准时所在的任务里有效，对话移到别的任务要重新申请；看不出对话在哪个任务里时请求被拒绝（`task_unknown`）。卡片上的对话、标题和任务都取自 Shifu 启动它时的登记，所以终端工作台和桌面应用里同名的对话不会混在一起。
- 电脑操作的 MCP 工具同样需要授权，`get_desktop_state` 和 `zoom` 也是，显示器截图随之打开、只拍授权应用的窗口。不是 Shifu 启动的 MCP 客户端用新的 `request_access` 工具为这个连接申请，卡片上会注明，批准的授权不限任务，批准后同一个连接就能用。
- 用快捷键复制、剪切、粘贴（Cmd+C/X/V）和 `paste-text` 一样，要等你空闲，`computer_foreground: never` 时不发出。
- 电脑操作能看整个桌面了：`shifu computer get-desktop-state` 列出各显示器、前台应用和每个显示器上的在屏窗口（应用、窗口 ID、标题、位置）；密码管理器和 Shifu Computer Use 自己的窗口不在列表里。整屏截图只拍当时列出的、允许出现的窗口，有了按任务授权（见上）后只拍授权应用的窗口。
- 看不清的地方可以放大：`shifu computer zoom` 按窗口里的一块区域，以原生分辨率裁图。`get-app-state --element-frames` 给每个控件附上它在截图里的像素框，按像素找控件不用再自己换算比例。
- 按截图坐标操作更稳：每张截图带 `captureId`，坐标点击、滚动、拖拽加 `--capture-id` 后，若窗口已移动或目标点被新窗口（表单、对话框、弹层，包括截图里看不到的被排除应用）盖住，就不发送，返回 `stale_capture` 请先重新观察；一个 ID 只能用一次，60 秒内有效。拖拽途中终点变了会就地松开并说明结果未知，不会拖回去。`--capture-id` 只用于后台动作，不和 `--restore-window` 同用。按控件索引但只能按像素派发的点击、滚动、拖拽也做同样的核对（对照交给你的那次读取；`--wait-for` 之后先重新读取）。需要同时更新 `shifu` 命令行和 Shifu Computer Use 辅助程序；旧辅助程序会得到 `feature_unsupported`，请求不发送。
- 电脑操作有了 MCP 入口：`shifu computer mcp` 把看窗口、点击、输入、滚动、拖动等操作作为 MCP 工具提供，只能用 MCP 工具的 Agent 也能用（Claude Code：`claude mcp add shifu-computer -- shifu computer mcp`；Codex 的写法见 docs/COMPUTER-USE.md）。截图直接作为图片返回，模型不用再自己去打开文件；不打断本人的规则和 `background_only` 与命令行完全一样。每个连接有自己的会话，两个客户端读同一个窗口不会混用对方的控件索引；按控件索引的动作要带读出索引的那次快照 ID（`snapshot_id`，命令行是 `--snapshot-id`），动作工具需要本版本的辅助程序。
- 电脑操作的 MCP 入口补上了整个桌面和放大：`get_desktop_state` 列出各显示器、前台应用和在屏窗口（显示器截图需要授权），`zoom` 按原生分辨率裁出窗口的一块并作为图片返回，它的 `captureId` 可以用于坐标点击；窗口读取和动作都能加 `element_frames`，给出每个控件在截图里的像素框。
- 排队中的动作在本人按 Stop 再 Resume 后被拒绝时，操作记录写的是这个动作本身（例如点击），不再写成一次窗口读取；按控件序号输入文字时，用窗口 ID 读、再用窗口序号输入，不会再误报控件已变。
- Computer Use 可以一键停止：`shifu computer stop-all`（或桌面应用写同一个开关）让所有 Agent 立刻停止改变屏幕和占用前台，后台读取照常；等本人空闲中的请求也会被取消，按页滚动和拖动在两步之间停下并松开鼠标。恢复只由本人：`shifu computer resume` 由 macOS 确认本人，在 Agent 对话里运行直接拒绝。每个改变屏幕的请求和每次拒绝都记入 `~/.shifu/computer/actions/`（谁、哪个任务、哪个应用、做了什么，以及调用方本来就收到的前后截图），从不记录输入的文字，14 天后自动删除。系统密码和同意提示、系统设置、任何密码框和有密码框的登录窗口不再接受 Agent 输入（登录由本人完成），辅助功能说不出焦点在哪时也不再用合成输入打字，Shifu 自己的窗口既不能操作也不能读取或截图；钥匙串访问和“密码”App 与其他密码管理器一样完全拒绝。（辅助程序需重新安装）
- 桌面 App 能看到 agent 在这台 Mac 上做什么，并一键停下：当前任务有对话在操作电脑时，任务条右侧亮起一个会飘出光点的小球，写着对话名和应用；点开（或菜单 Shifu → 电脑操作…、任务右键菜单）是记录面板，按对话分组列出每一步、结果标记（被拒绝的一步用一句话说明原因）和操作前后的截图。大号「停止电脑操作」按钮和全局快捷键 ⌃⌥⌘. 立即停下所有电脑操作（agent 本身照常运行）并收回已批准的权限，没能停下时标记变红并说明原因（快捷键还会发系统通知）；恢复只能由本人在面板里点，之后每个任务要重新申请。面板里还能关掉屏幕上的 agent 光标。系统要求减少动态效果时不显示光点。
- 电脑操作可以在屏幕上显示 agent 光标了（默认关）：在桌面 App 的电脑操作面板里打开「屏幕上显示 agent 光标」，agent 每次操作的落点会亮起一个柔和的蓝色光圈，从上一个位置滑过去，点击时迸出一小簇火花，一秒内淡出。它画在不接收鼠标、不抢焦点的透明浮层上，不移动真实鼠标，也不会出现在 agent 拿到的截图里；系统开了「减少动态效果」时只有光圈。`control.json` 里没有 `overlay` 字段时按关处理。需要更新 Shifu Computer Use 辅助程序。
- Computer Use 在本人打字时暂停：Agent 要改变屏幕的动作若对准的正是本人正在打字的应用（它在最前面，最近 3 秒内有按键），先等本人停手再发，只发一次；一直在打字就放弃并返回 `user_active`（`foregroundGate.reason: "typing"`），动作记录里记一行。发出前一刻本人又开始打字，动作直接被拒绝、不会自动重发，Agent 需要重新观察。对别的应用的动作和读取不受影响。（辅助程序需重新安装）
- Computer Use 的几处小修正：整屏 zoom 被拒绝时也记入动作记录；动作记录里的显示器序号和窗口所在显示器在上下叠放的多显示器上也正确（跨两块屏的窗口算在占得多的那块）；前台逐字输入在读完焦点输入框之后再确认一次目标窗口和焦点仍在刚核对过的输入框，最后再确认目标应用仍在前台，本人中途切走应用或焦点跳到密码框时剩下的字不发；带截图 ID 的后台点击若在核对之后目标窗口关闭，返回 `stale_capture`（重新观察），不再提示改用前台；说明里改正按控件索引的前台拖拽：它在拿到前台之前就被拒绝（`pixel_fallback_needs_background`）。（辅助程序需重新安装）
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.18 预发布 · 2026-12-07

- 一个任务一个窗口：有几个对话的任务打开时只有组长的标签（已存的布局照旧）。点任务里别的对话（对话栏、侧栏、"等你"列表），它在组长窗口右侧的抽屉里打开，就是它真正的终端，可以在里面批准或回答；"在标签页打开"把它变成标签，已有标签的对话照旧在标签里打开。别的对话在等你批准或回答时，对话栏下面一行写着是谁、等什么，点"去回答"打开抽屉，答完它自己关上。打开任务落在组长上，不再跳到等你的那个对话。只需更新 App。
- 自动汇报：一个对话用 shifu tell 把事交给另一个对话，对方做完时，它最后的话会自动发回给交代的那个对话，不用你在中间传话。你自己开始的一轮、shifu ask（有 shifu reply）和汇报本身都不会再触发汇报。任务的记录里显示为「汇报」；对话栏上的「自动汇报」开关可以按任务关掉。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.17 预发布 · 2026-12-06

- 一个任务一扇门：任务里有几个对话时，排在最前的是组长（右键别的对话或它的标签可「设为组长」，拖到最上面也一样），旁边标「组长」。这样的任务在侧栏默认收成一行，写着组长在做什么、其他对话各几个在等你、在干活或做完了；点任务就到组长，有对话在等你时先到它。`shifu status` 会标出组长，对话开工时被告知谁是组长，新对话加入时组长会收到通知。
- 透过玻璃看：一个任务有几个对话时，对话区上方有一条小栏，每个对话一个名字，组长在前，带状态点；需要你的对话加粗。鼠标停在名字上，就能看到它最近显示的几十行（只读，开着时自动刷新），不用为它开标签页；点名字把它的标签页放到最前。「只留组长」把这个任务里其他对话的标签页收起来，对话照常运行，撤销一次全部回来。
- 任务记录：任务行上的记录按钮或右键「查看记录」，按时间倒序列出这个任务里各对话互相交代、提问、回答和签字的事；`shifu record [任务]` 在终端里看同一份。记录读的是 Shifu 本来就留着的内容，不另存东西；从现在起，对话之间发的消息会注明是谁发的，没写 `--from` 也一样。
- 省内存：答完一轮、在等你回复的对话，闲置超过设定时间（默认 4 小时；在进程监控里改：从不 / 1 / 4 / 24 小时）就由 Shifu 关掉，显示「睡着」。点开它，或别的对话用 `shifu tell` / `shifu ask` 给它发消息，都会按会话编号接回原来的对话，消息在它准备好后送到。它下面还有程序在跑、或输入框里有没发出的字时不睡。窗口隐藏或最小化时，Shifu 自己的定时刷新和转圈动画也暂停，进程检查放慢到每分钟一次。
- 对话之间的消息送得到，送不到时也看得见：终端没有颜色时（比如 tmux 里带着 `NO_COLOR`），屏幕上任何一个链接都会让 Claude 建议的下一句话被当成你打的草稿，发给这个对话的消息要等到它下一轮才送进去，现已修复。排队超过一分钟的消息，会在侧栏收件对话那一行显示信封标记，悬停可看有几条、等了多久、为什么没送进去。`shifu tell` 没能送进去时会说明原因。`shifu ask` 现在也能问 Antigravity、Kimi 等对话。终端停在往回翻看的位置时，消息等你回到最新输出再送。
- 点一下已退出对话的顶部标签页，和点侧栏里它的名字一样，会恢复这个对话；用键盘选中标签页也算。重启后恢复布局、切换任务、标签页自己被顶到前面，仍然不会自动恢复任何对话。
- 操作快过启动和保存时，窗口不再乱跳：连按两次 ⌘T，两个标签都会打开并保留；新任务还在启动时点了别的任务，就留在你点的那个；较早的回复晚到，不再让刚建的任务从侧栏消失；下次打开 Shifu 时回到你最后看的那个任务。
- Agent 回复里的文件链接：Codex 回复里只显示标题的本地文件链接，鼠标刚移到就点、回复刚结束时点、或标题在窗格边缘折成两行时，也会弹出 Shifu 的文件菜单；以前这类点击会落到 Codex 自己的终端阅读器里。Codex 回复里带行号的文件链接（如 `main.rs:42`）现在能点开；路径换行时，续行的缩进不再打断链接。Codex 对话中的文件链接失效时，Shifu 会提示文件不存在，聊天仍留在原处。
- 预览更安全：在标签页预览的本地网页只能用自己文件夹里的文件和公开的 https 资源；不能再向任何服务器发请求，不能通过 http 访问本机或内网的服务，也不能把表单提交到别处。需要实时取数据的页面请用默认浏览器打开。页面一次整个载入的单个文件上限为 64 MB（视频和音频不受影响），同时打开的预览上限为 128 个，Markdown 预览会说明有几张图片因此没有加载。图片或链接的文件名里带 `%` 不再让 Markdown 预览变成空白。
- 搜索对话（⌘K）现在搜得到 Kimi Code 的对话。很大的对话记录改成一行一行读，第一次搜索不再一次占用上百 MB 内存；`~/.codex/sessions` 里有互相指向的文件夹链接时不再卡死。
- 准备环境：`~/.shifu/runtime` 里某个版本的目录不完整时，Shifu 自带的 Node.js 能自己修好，以前每次都下载完再失败；你终端里的 `NODE_OPTIONS` 和 `~/.curlrc` 文件不再影响安装。「准备情况」和「欢迎指南」在安装、登录的标签页还没打开时被关掉，不会再留下点了没反应的「返回准备情况」按钮或一直显示「进行中…」的那一行，藏起来的窗口能从菜单带回来。
- `shifu sign` 在对话被 `shifu act right`、`below`、`own` 挪到别的页以后照样能签字。师傅签字（`shifu sign --master`）只在你本人从自己的终端输入时才弹出 macOS 认证；从 Shifu 对话里或没有终端的地方运行会直接拒绝，不弹窗。
- 另外：进程监控在使用逗号小数点的系统语言（如德语、法语）下也能显示 CPU 占用，读取进程列表和「准备情况」里的检查都有时限；新建会话菜单和侧栏为 minimax-code 显示 MiniMax Code 官方图标；Autopilot 交给判断器的是真正的对话记录路径，超时的进程恰好已经退出时仍然报告超时。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.16 预发布 · 2026-12-02

- 新用户从自己的工作区开始：「我的 Bot」一开始是空的，项目经理和每日分析要从「添加或移除 Bot」里加，它们的文件夹也等到打开时才建；之前用过 Shifu 的人保持原来的样子。新建任务和项目行上的「+」不再列出或默认选中项目经理、每日分析或 Bot 自己的文件夹；新建任务保持你当前所在的自己的项目，否则选你最近的项目，没有就请你选一个。打开过项目经理不再让首次使用的引导消失，「帮助 → 欢迎指南」随时可以再打开它。在引导里安装 Agent 时开的终端任务不再算作你的项目；在「准备情况」里点「登录」，终端开在你点它的那个任务里。
- 重新打开对话时，回到它自己的历史：从没收到过输入的对话（包括 tmux 或 Mac 重启后、Agent 只报了一次启动的）重新开始，不再接上同一文件夹里别的对话。恢复时刚好进来的输入和会话 ID 不会被覆盖；全新启动会忘掉上一段会话的 ID。恢复失败后点「重试」会再恢复同一段会话；tmux 没能启动时，原来的会话 ID 和之后的更新都保留。在 Agent 自己的恢复菜单（包括 Pi、StepFun 的 `/resume`）里选过的会话，没发新消息就关掉，再打开仍是那段会话；这要靠 Agent 报告选了哪段会话，opencode 不报告。这次更新之前留下的对话记录，恢复方式和以前一样。
- 关掉闲着的对话来省内存：进程监控里可以关掉答完一轮、在等你回复的对话（要再点一次确认，不会自动关）。只列出存下了会话编号的对话，关掉后显示「已退出」，点开会按编号接回原来那一个。确认后一个一个地关，每关一个之前都再看一眼：期间有了新动静、开始干活、问了你问题、或者被你在屏幕上打开（分屏也算）的会跳过并告诉你。在等你批准或回答提问的、正在干活的，以及升级前的旧记录（等它下一轮答完）都不会被列出来。Codex 对话的记录读不准时（弹出的提问还没确认送达、回执读不懂、记录还在写），这个对话就不关。
- 打开显示「运行中」的任务时，会显示正在工作的对话，即使上次停在文件标签页或已收起该对话；固定的项目经理和每日分析两行也一样。启动过程中答完的那一轮，现在会及时清掉「运行中」标记。
- 看得见 Shifu 加了什么、谁签了字：只读命令 `shifu added` 列出生成的钩子文件、Agent 配置里的 Shifu 钩子、默认启动命令和会话说明（`--context` 显示固定说明的原文，`--json` 输出结构化报告）。任务成员用 `shifu sign` 记录检查内容、结论和提交；`shifu signs` 看历史，`shifu status` 显示最新签字。对话的签字只在 Shifu 能确认它属于这个任务时才记录；师傅签字（`shifu sign --master --task …`）由 macOS 做本人认证。签字历史是本机文件，你自己的账户可以修改。`shifu status` 还会说明消息为什么排队超过一分钟；JSON 报告包含队列长度、最早消息的时间和上次投递检查的结果。
- Codex 回复里的本地 HTML 链接，标题带行内代码时也能在当前对话所在的标签组打开可运行的页面。查看源码后再点一次链接，会回到页面。
- 项目经理和每日分析的默认说明跟随桌面语言，你改过的角色文件会保留。英文的每日分析能识别英文请求，也能识别原有的中文定时请求。GitHub 上的 Agent 接入说明（`docs/AGENTS.md`）现在是英文版，中文版在 `docs/AGENTS.zh-CN.md`。
- 更稳：收件箱扫描会跳过隐藏文件，macOS 生成的 AppleDouble（`._*`）附属文件不会再中断排队消息的投递。Autopilot 写完最后一条事件后才报告 `stopped`，调用方此时可以安全地清理运行目录。Codex 对话记录被整个换掉（长度不变）时，搜索和「待回答」提示可能还停在旧文件上，漏看新出现的提问；现在换了文件会从头再读。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.15 预发布 · 2026-12-01

- 没有 Node.js 也能装 Agent：在没装 Node 的 Mac 上点 Codex、Gemini CLI、Qwen Code、CodeBuddy、opencode 或 Pi 的「安装」，Shifu 先从 nodejs.org 下载官方 LTS 版 Node.js（核对校验值）放进 `~/.shifu/runtime`，再用它装 Agent。不用管理员密码，不动系统、Homebrew 和你的 npm 设置；你自己装的 Node 和 Agent 仍然优先。StepFun 也有了「安装」按钮。「准备情况」显示它的版本，可更新、移除；命令行是 `shifu node install|update|remove|status`。
- 语言可以自己选：菜单「Shifu → 语言」和「外观…」里有「跟随 Mac / English / 中文」，选一次，窗口、菜单、通知、`shifu` 命令行、新对话收到的说明和远程入口都用它。窗口、菜单和通知在 Shifu 重启后换语言（面板里可以直接重启，Agent 对话不受影响）；正在运行的远程入口重启后才换。
- 内存看得见：进程监控、侧栏悬停和 `shifu status` 都显示每个对话占的内存（连同它开的 node、MCP 服务、浏览器等；`--json` 里是 `memory`）。本机内存紧张时右下角的内存变色，并在 macOS 弹「应用程序内存不足」之前发一条通知，列出最占内存的三个对话，点它打开进程监控。
- 第一屏更简单：只默认勾上最近改过的 1 个项目（原来是 5 个），点「开始」只开一个任务、一个 Agent，不会让 Agent 自己的首次设置重复 5 遍。没找到项目或查找没找完时会说明，并说下一步；「开始」灰着时旁边写原因；查找受保护文件夹的按钮写出它会找的每一个。
- 还没打开过 App 时，`shifu` 命令行也说这台 Mac 的语言（先看终端的语言环境，再看 Mac 的首选语言）。`shifu new <Agent>` 先检查 Agent 的命令：没装时直接说哪个命令没找到、怎么装，不再开出一个马上退出的对话。`shifu status` 也列出终端工作台里的对话，`shifu agents` 的表格跟着语言走。
- GitHub 上的 README、安装说明和远程中继说明默认打开英文版（中文版是 `README.zh-CN.md`、`docs/INSTALL.zh-CN.md` 和 `docs/REMOTE-RELAY.zh-CN.md`）。网站照旧：`/` 是中文，`/en/` 是英文；两种语言的网站和 README、安装说明一样，快速开始都缩成四步。
- 在文件时间精度较粗的文件系统上，收件箱刚查过就排进来的消息会在下一次轮询送达，不再等一分钟后的复查。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.14 预发布 · 2026-12-01

0.4.13 没有单独发布，这一版也包含它的全部改动（更多命令是英文、排队的长消息存成文件、`shifu remote` 用 App 自带的远程入口，详见 0.4.13 的说明）。

- 先知道这两点：`shifu web` 的任务页不再能打开本机和内网地址（回环、私网、云元数据等；重定向、页面里的请求和解析到内网的域名同样被拦），确实要打开本机页面时，在启动 `shifu web serve` 时用 `SHIFU_WEB_ALLOW_LOCAL` 或 `--allow-local` 写明放行的主机或「主机:端口」（[示例](WEB-POOL.md#本机与内网地址)）；两者只在服务启动时读取，给 `open` 加参数或服务启动后再设环境变量，不会改变正在运行的服务。权限设置损坏、读不出来或值不认识时，Agent 改为按它们自己的方式请你确认，不再按免确认启动。
- `shifu remote` 也跟着语言走：帮助、提示、报错，以及它给管理页、手机页和 App 的提示，按设置里选的语言（settings.json 的 `language`），没选时按 App 记下的 Mac 系统语言显示，英文 Mac 上不再是中文；`--json` 等数据不变。正在运行的远程入口保持启动时的语言，重启它才会跟上。`shifu remote link` 显示实际的管理页端口。在普通终端里直接运行 `shifu`（没设 `SHIFU_HOME`）没选语言时，也按 App 记下的系统语言。
- 远程连接更稳：一台卡住的设备不再拖住同一台 Mac 的其他设备，Mac 睡眠或换网络后马上接回，掉线的设备立即让出名额；`shifu remote serve` 和中继收到 SIGTERM 时正常退出。
- App 更顺：终端狂刷输出时不再越吃越多内存、拖卡窗口；新建对话、读大文件、查用量改在后台做；子进程超时会被结束回收，不再卡住或留下僵尸进程。
- 文件更安全：名为 .md 的符号链接指向非 Markdown 文件时，编辑器拒绝保存（指向另一个 Markdown 文件的照常写入目标）；同一个运行中的 Shifu 里，基于同一原文的两次修改只保存一次，另一次提示文件已被修改（分开运行的两个 Shifu 仍可能都显示保存成功）；崩溃留下的临时文件不再让保存失败；拖入的文件上限 100 MB；对话记录、设置和配置都整份写入。
- 预览网页更安全：在 Shifu 里打开的 HTML 仍能跑自己的脚本和样式，但读不到电脑上的其他文件，也碰不到 Shifu 窗口；用脚本读取同目录数据文件的页面可能显示不全，请用默认程序打开。后台终端不能再借 OSC 52 改写剪贴板。
- 名字里带引号、`$`、`;` 的文件夹或对话不会再截断或执行命令；对话名统一检查，文件夹名只差 `.` 和 `_` 的两个对话不再共用一个 tmux 会话。这两项要 App 和命令行一起更新：在终端里另装过 `shifu` 的，请也换成新包里的。
- `shifu ask` 不会再读到写了一半的答复，也不会弄丢恰好在超时前后送来的答复。`shifu web` 的网页任务池并发打开不再超额，卡住的页面按时失败、断开后会重连。
- 合盖模式首次授权时，管理员脚本直接交给系统授权窗口，不再先写到可被改动的文件里。应用内更新源不会再被退回旧版本。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.13 预发布 · 2026-11-30

- 英文系统的 Mac 上，更多命令是英文了：`shifu help`，以及 `new`、`act` 和终端工作台（侧栏、菜单、标签）、`find`、`computer`、`browser`、`web`（包括它的网页任务池，每个请求按调用方的语言回复）、`workspace` 的用法、报错和给 Agent 的指南。`shifu remote` 从 0.4.14 起也是英文。Shifu 用来识别屏幕内容和 App 读取的文字保持不变。
- 排队发给对话的长消息会存成文件，输入框里只放一行指向它的说明；这行说明在中英文下都保证够短，消息编号很长时文件名也会缩短，不会覆盖别的消息。
- `shifu remote …` 直接用 App 自带的远程入口（包括它的网页），不用再从源码安装；通过链接调用的 `shifu` 也能找到所在的 App。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.12 预发布 · 2026-11-30

- 在 Shifu 里让一个 Agent 用 `shifu new` 开的新对话，现在和 App 里新建的一样有自己的会话，App 能直接打开。以前它被放进终端工作台的窗口里，App 报「can't find session」或「会话还未接回」，对话看着像没在工作；已经这样的 Agent 对话，打开时会自动接回。终端工作台里旧的纯终端标签（系统自带的 shell）Shifu 认不出身份，不会自动搬，提示会说怎么在工作台里继续用它。
- 打不开对话时的提示会说明是哪个对话、该怎么办，并跟随菜单语言；几条提示各自显示，可以单独关掉，不再互相覆盖。
- 左侧栏可以调宽窄：拖它的右边缘，松手后记住；双击边缘恢复默认宽度。窗口窄时侧栏会让出终端分屏需要的宽度。「外观…」里也多了「侧栏宽度」，侧栏字号还可以用 ⌥⌘= / ⌥⌘- / ⌥⌘0（菜单「显示」里有）。
- 在英文系统的 Mac 上，Shifu 命令行和它给 Agent 的说明也是英文了：新对话收到的说明、`shifu status`、`tell`、`ask`、`reply`、`read` 的输出和转发前缀。settings.json 里写 `"language": "zh"` 或 `"en"` 可以自己指定。
- 刚开、还没人输入过的 Codex 对话（Codex 0.171 起的新欢迎画面）显示为「空闲」，能收到 `shifu tell`、`shifu ask` 和第一条排队消息。
- tmux 重启后，新对话不会占用旧对话的记录；关闭对话时若无法确认窗格状态，Shifu 会保留记录并提示错误。
- 桌面版可以关闭旧工作台里已退出的对话；两条记录指向同一个窗格时，Shifu 会保护仍在运行的对话。
- 同时开几个 Claude 对话时偶尔有一个启动失败（「claude-hooks.json is not valid JSON」），已修好。
- 同一台远程 Mac 在两个中继上都留有连接时，命令行会列明两个中继和保存名称，提示按名称连接。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。从 0.4.7 起签名相同，授权全部保留；从 0.4.4–0.4.6 更新过来时，Computer Use 助手要在「系统设置 → 隐私与安全性」里重新打开「辅助功能」和「屏幕录制」，macOS 也可能再问一次桌面等文件夹的访问；反复弹出时见 [macOS 权限说明](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.11 预发布 · 2026-11-30

- 窗口最左侧新增一条窄工具栏，放着侧栏开关、搜索对话和更新；对话列表收起时它也一直在。
- 更新卡片在工具栏的更新图标旁打开，随时可以点「收起」：有新版提示时、下载中、已是最新时都行。下载照常继续，再点更新图标就能看到同一张卡片和实时进度；安装失败时仍会出现重试。
- 新建对话时选 Claude 的长上下文模型（如「Opus 1M」）不再报「model "opus[1m]" is not a model id」，可以正常开出对话。
- 对话记录更可靠：tmux 偶尔一次查询失败时，不再把还在运行的对话当成已退出；同时新建两个对话也不会抢到同一个名字。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。0.4.7 及之后版本的 macOS 授权会保留。从 0.4.4–0.4.6 升级时，macOS 可能要求重新授予文件夹访问、辅助功能和屏幕录制权限。详见 [跨版本的 macOS 授权](MACOS-PERMISSIONS.md)。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.10 预发布 · 2026-11-30

- 下载更新时卡片可以收起：「以后」变成「隐藏」，点了下载照常进行；右下角的更新图标保持蓝色，点它（或菜单「检查更新…」）就能再看到进度。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版；与 0.4.7 起的版本签名相同，授权全部保留。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.9 预发布 · 2026-11-30

- 窗口右下角加了更新图标：点它检查更新；有新版时图标变蓝并带一个小圆点，点「以后」关掉卡片后，再点图标就能重新打开。
- 换签名后的那条侧栏提示改用普通文字颜色，按钮单独一行，不再像报错。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版；与 0.4.7、0.4.8 签名相同，授权全部保留。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.8 预发布 · 2026-11-30

- 换了签名证书的更新后，不再因旧版留下的后台程序反复弹「访问桌面文件夹」：Shifu 启动时停掉旧版留下的网页助手和电脑操作组件、重启远程服务；对话若还跑在旧版下，侧栏提示有几个对话，可点「重启对话」（正在进行的工作会停下，点开对话即恢复）或「以后再说」。第一次装上这一版时还不知道旧版用的什么签名，只提示、不自动停；以后同一证书的更新什么都不动。
- 0.4.7 与这一版签名相同，授权全部保留。从 0.4.6 及更早版本升级，请看 0.4.7 的说明。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.7 预发布 · 2026-11-29

- 经 Apple 公证：下载包改用 Apple 开发者证书（Developer ID）签名并经 Apple 公证：第一次打开时 macOS 只问一句是否打开，不用再去「隐私与安全性」里放行。签名换了一次，所以从 0.4.6 及更早的版本升级时，macOS 会把电脑操作组件当成新程序：新版第一次打开时 Shifu 会提示一次，请在「系统设置 → 隐私与安全性」里给 Shifu Computer Use 重新打开「辅助功能」和「屏幕录制」（旧的那一项可以先用“−”删掉）；Shifu 访问「桌面」「文稿」等文件夹的授权也可能再问一次。只需这一次，以后各版签名相同，授权保留；应用内更新照常可用。如果点了「允许」仍反复询问「桌面」等文件夹，是旧版拉起的后台程序还在用旧签名：退出 Shifu、重启一次 Mac 即可，对话点开会接着原来的会话（详见[跨版本的 macOS 授权](MACOS-PERMISSIONS.md)）。
- 打开没有默认程序的文件（如 .csr、.pem、.log）时，文本文件用默认文本编辑器打开，其他文件在访达里显示，不再报错。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。

本包由 GitHub 云端从公开源码构建，用 Apple 开发者证书签名并经 Apple 公证；构建来源见包内 BUILD-INFO.json。

### 0.4.6 预发布 · 2026-11-28

- 英文系统上整个窗口都显示英文：侧栏、状态、标签、右键菜单、终端面板、用量、通知和更新卡片。中文系统不变。
- 更新卡片里的说明分段、分条显示。
- 一键安装 Agent 更可靠：npm 的全局目录不能写（用 nodejs.org 安装包装的 Node）时，改装到 `~/.npm-global`，不用管理员密码；opencode、Factory Droid、Crush 在新版 npm 下也能装上真正的程序；安装没成功时显示「没装完，见标签页」，可以再装一次，不会一直停在「进行中…」。
- 0.4.4 及之后的版本可以在 App 里直接更新到这一版。

本包由 GitHub 云端从公开源码构建，用 Shifu 自己的固定证书签名、未公证；构建来源见包内 BUILD-INFO.json。

### 0.4.5 预发布 · 2026-11-28

新 Mac 上开箱即用：

- 不用先装 tmux：Shifu.app 自带一份，没装 tmux 时就用它；已经在用自己 tmux 的照旧。
- 缺 Agent 时点「安装」：官方安装命令在 Shifu 的终端标签里运行，装好后自动出现在列表里；需要 Node.js 的 Agent 会先说明，Claude Code 不需要 Node，排在最前。没登录的 Agent 点「登录」。
- 「准备情况」多了浏览器、电脑操作和通知三行，每行一个按钮。
- `shifu browser` 第一次用时自己装好运行时（需要 Node.js 20+），`shifu computer` 第一次用时装好 App 自带的辅助程序，再由你授权；都不再需要 Shifu 源码。
- 0.4.4 可以在 App 里直接更新到这一版（Shifu →「检查更新…」）。

本包由 GitHub 云端从公开源码构建，用 Shifu 自己的固定证书签名、未公证；构建来源见包内 BUILD-INFO.json。

### 0.4.4 预发布 · 2026-11-28

下载包现已包含 0.4.3 之后的改动，App、CLI 和可选电脑操作组件配套提供：

- 应用内更新：从这一版起 Shifu 能在 App 里更新自己。菜单 Shifu →「检查更新…」，打开后每天也会悄悄查一次；有新版时右下角出现一张卡片，点「更新并重启」就下载、核对签名、替换并重新打开，Agent 对话在 tmux 里继续运行。App 自带的命令行和已装的电脑操作组件一起更新。0.4.3 及更早的版本要最后手动下载一次。
- 只装 App 就能用：App 自带同版命令行，对话状态、提醒和项目经理不用另装 `shifu`；只有在终端里用 `shifu` 时才需要另装。
- 第一次打开是一屏引导：自动找出这台 Mac 上的 Agent 和常用代码文件夹里的项目，勾选后点「开始」，每个项目建一个任务并打开第一条对话。缺 tmux 或 Agent 时列出安装命令，以后在 Shifu 菜单的「准备情况…」里再看。修好新装后选不了文件夹、建不了任务的问题；空白页可以「添加项目」。引导、新建任务窗口和空白页在英文系统上显示英文。
- 权限：全新安装在第一次开对话前问一次（引导里就是「免确认」开关），默认「按 Agent 自己的设置」；从旧版升级的保持原来的设置。Antigravity 只在 Shifu 以免确认启动它时才自动放行工具调用。
- 更多 Agent：装了 Aider、Goose、Amp、Cursor CLI、Factory Droid、GitHub Copilot CLI 或 Crush 就会出现在新建列表（侧栏只显示在运行）；自己的 CLI 可以写进 `~/.shifu/app/agents.json`；`shifu agents` 列出每个 Agent 在哪、是否登录、怎么回报状态。修好新建任务里选不了 Agent 的下拉框。
- Agent 启动几秒就退出时（没装、没登录、Node.js 太旧），面板说明原因，给出可复制的安装或登录命令和最后几行输出；「重试」按原来的方式重新启动。
- 「在等你」按急的程度排：先是等批准的，再是在问你的，最后是做完了的；每行一句话说它要什么（如「要运行：git push」）。子 agent 的批准不再漏掉，⌘J 和 `shifu jump` 先跳到最急的那个。
- 菜单「文件 › 打开文件…」（⌘O）可以在 Shifu 里打开任意文件；Word 预览加上 DOC、RTF、ODT，看不了的文件提示用默认程序打开。
- 侧栏：新选的文件夹马上出现在侧栏；把对话拖到还没有任务的文件夹就在那里建任务，文件夹右边的 × 把它从侧栏拿掉（磁盘上的文件不动）。「我的 Bot」可以加入动物伙伴，或随机挑一只。用量面板只显示装了的 CLI，暂无数据的收起来；Claude 额度优先显示定时查询的结果。
- 浏览器和电脑操作不再打扰你：`shifu browser open` 默认不弹窗口（要看时加 `--show`）；`shifu computer` 要用前台或剪贴板时，等你停手再做（最多等 90 秒），做完还原原来的应用、窗口和鼠标位置；能按控件输入文字并回读确认。`shifu web` 页面重载后不会写进换掉的控件。
- Codex 回复里一个标题对应多个文件时，路径含编码中文的文件也能列出。
- 0.4.3 及更早的包继续保留。

本包由 GitHub 云端从公开源码构建，用 Shifu 自己的固定证书签名、未公证；构建来源见包内 BUILD-INFO.json。从 0.4.1 及之后的版本升级不用重新授权电脑操作。

### 0.4.3 预发布 · 2026-11-23

下载包现已包含 0.4.2 之后的改动，App、CLI 和可选电脑操作组件配套提供：

- 对话之间能问能答：`shifu ask <对话> <问题>` 等对方用 `shifu reply` 回答（默认等 100 秒，晚到的回答会连同问题排进提问的对话）。`shifu tell` 发给 Claude、Codex 对话时也走同一个排队：等输入框空了再发，不覆盖草稿。很长或多行的消息存成文件，输入框里只放一行路径，不再卡在输入框里。
- 新 Agent：opencode 和 Pi 成为正式支持的 Agent，侧栏能显示运行、等你确认、提问和结束；装了 Gemini CLI 也会出现在新建列表里（暂不显示状态）。
- 侧栏对话的右键菜单和标签页的一样，侧栏里也能直接改名；去掉「用回话题名」和「消息送达状态」（`shifu inbox` 仍可查看送达）。
- 新建任务：项目改成下拉框，同名文件夹带上路径；窗口矮时「建立」按钮固定在底部，不会被挤出窗口。
- 终端：Codex 回复里一个标题对应多个文件时，点开弹出 Shifu 的文件菜单，不再由 Codex 打开失败；修复快速改窗口大小后同一行画两遍。
- 关了颜色（NO_COLOR）的 Claude 也能正确送达排队消息，不再把它的建议当成草稿。
- 电池供电合盖继续运行时，接着的外接屏幕会被重新唤醒。
- `shifu new --help` 等命令打印用法，不再开出一个叫 help 的空任务；Antigravity 对话在发出第一条消息前，「复制会话 ID」也会显示并说明原因。
- 0.4.2 及更早的包继续保留。

本包由 GitHub 云端从公开源码构建，用 Shifu 自己的固定证书签名、未公证；构建来源见包内 BUILD-INFO.json。从 0.4.1 或 0.4.2 升级不用重新授权电脑操作。

### 0.4.2 预发布 · 2026-11-22

下载包现已包含 0.4.1 之后的改动，App、CLI 和可选电脑操作组件配套提供：

- 重启以后改为点开才恢复：Shifu 启动时不再一次把所有对话拉起来，点开哪个对话（包括项目经理、每日分析），哪个接回原来的会话；没点开的显示「已退出」，悬停或右键可看到「恢复会话」。
- 「在等你」：打开同组里的一个对话，不会再把另一个在等你的对话一起消掉，只有在眼前停留一会儿的才算看过。右键菜单新增「标为未读」，看过的回复重新加粗、回到「在等你」；新增「置顶」，任务固定排在本项目最上面。对话标签的右键菜单去掉「移到下面」「移到右边」，直接拖动标签即可。
- 新建对话：类型改成下拉框，只列出这台 Mac 上真正装了的 Agent（按终端的 PATH 找，nvm、volta、bun 装的也算），没装的点名字打开安装说明。新建任务时可选权限：默认免确认，或改用各 Agent 自己的设置。
- 用量：左下角显示下一次额度重置的倒计时，按整天整小时往下取，例如「6d6h」；展开后每个周期的重置时间排在「周」「5h」两列下面。
- 外观：终端字号 10–24、侧栏 80%–150% 可调，终端也能用 ⌘= ⌘- ⌘0。菜单栏跟随系统语言。
- Codex：后台整理记忆时不再把对话误标成已退出，Word 等文件链接照常从 Shifu 打开；全屏和分屏里的文件标题、分行路径都能点开。
- 新命令 `shifu find`：按“我发你的那张截图”“微信里这周收到的文件”这类描述，列出拖进 Shifu、贴进 Codex、微信收到、下载文件夹和 Spotlight 里的候选文件。
- 电脑操作：能读隐藏和最小化的窗口，窗口序号按应用区分，动作后核对新窗口和控件状态。
- 修复同一个对话同时出现在两个任务里的问题。
- 0.4.1 及更早的包继续保留。

本包由 GitHub 云端从公开源码构建，用 Shifu 自己的固定证书签名、未公证；构建来源见包内 BUILD-INFO.json。从 0.4.1 升级不用重新授权电脑操作。

### 0.4.1 预发布 · 2026-11-21

- 电脑操作的授权在升级后保留：下载包从这一版起都用同一张 Shifu 证书签名，macOS 认得是同一个程序，给 Shifu Computer Use 打开的辅助功能和屏幕录制，之后升级不用再开。从 0.4.0 或更早升到这一版还要再授权最后一次。证书是 Shifu 自己的，不是 Apple 颁发的，首次打开仍会看到 macOS 的提示。
- 点对话里的 .docx 路径，选「在 Shifu 中预览」可在标签页里读正文和表格；要编辑原件选「用默认程序打开」。
- 0.4.0 及更早的包继续保留。

本包由 GitHub 云端从公开源码构建，用 Shifu 自己的固定证书签名、未公证；构建来源见包内 BUILD-INFO.json。

### 0.4.0 预发布 · 2026-11-21

下载包现已包含 0.3.9 之后的改动，App、CLI 和可选电脑操作组件配套提供：

- 「在等你」：侧栏写出每个会话在等什么，跳过引用、链接和路径；把举例和真正等你回答的问题分开；本地待答的问题带问号显示；点开后移出提醒区，之后再出现的新问题会重新提醒。打开一个会话不再清掉其他会话的通知。单会话的任务同时显示任务名和会话标题。
- 多会话：一个会话正在投递消息时，其他终端照常能输入。右键 Claude 或 Codex 标签可查看最近 30 条排队消息的送达状态，也能撤回还没发出的；排队消息重新能送达 Claude 和 Codex。
- 重启以后：Mac 重启后会话自己回来，彼此错开启动；出错退出的会话会再试一次；长时间运行的会话可以接回，后台托管会核对结果。
- 进度页：每个任务一行，没写终点的任务收成一行；可以把清单里的一行交给任务里的某个会话；同一任务的会话共用一份记录；保存时不会覆盖会话同时改过的内容。会话每次启动都会被告知它属于哪个任务、终点文件在哪；手上的事和终点对不上时，照你当前说的做并告诉你。
- 终端：每个会话右侧有滚动条；Codex 选中旧文本后仍能一键回到最新，这个按钮在终端连上后才出现。Codex 终端里的文档链接、带空格的文件名、被折断的路径和中文括号里的路径都能点开；Office 文件用各自的应用打开。
- 窗口：git 卡住时窗口不再冻住；改过的角色说明会保留；App 和 CLI 版本对不上时会提示。
- 并行工作区：`shifu workspace list` 列出每个工作区的目标，并标出没登记的；用 squash 合并的分支算作已完成。
- 电脑操作组件改由系统直接启动，你在系统设置里为 Shifu Computer Use 打开的权限就是实际生效的那份。从旧包升级后需要重新授权一次。
- App、CLI 和源码里的版本号统一为 0.4.0。
- 0.3.9 及更早的包继续保留。

本包由 GitHub 云端从公开源码构建，临时签名、未公证；构建来源见包内 BUILD-INFO.json。

### 0.3.9 预发布 · 2026-11-19

下载包现已包含 0.3.8 之后的改动，App、CLI 和可选电脑操作组件配套提供：

- 进度页按任务分：每个任务一张卡，写着终点（做完是什么样）、重点（现在最该推的一件）和清单进度。可以在卡上自己写，也可以让一个会话起草；点「告诉这个任务的会话」后，它们会收到这份文件的位置，之后新加进任务的会话会自动被告知。项目目录里的 GOALS.md 清单另列一栏。
- 侧栏：点多会话任务那一行就能展开或收起它的会话；同一个任务里的会话可以上下拖动调整顺序，顺序会记住。
- 全屏时菜单栏和标题栏那条横带不再盖住侧栏顶部和标签栏，红绿灯按钮也不会再消失。
- [架构说明](ARCHITECTURE.md)补上了排队消息和任务终点两节。
- 0.3.8 及更早的包继续保留。

本包由 GitHub 云端从公开源码构建，临时签名、未公证；构建来源见包内 BUILD-INFO.json。

### 0.3.8 预发布 · 2026-11-18

下载包现已包含 0.3.7 之后的全部改动，App、CLI 和可选电脑操作组件配套提供：

- 界面：默认墨黑主题，侧栏和弹窗的辅助文字更清楚；浅色主题下 Codex 输入区为白底深字。任务的「＋」可直接打开普通终端。
- 侧栏：项目文件夹和同一项目里的任务都可拖动排序；会话多的任务可单独展开或收起。
- 用量：左下角每四秒轮到下一项额度，不再被一项占住；展开可看 Codex credits，新增 Qwen Token Plan 额度。
- 终端里的中文路径、Markdown 文件标签和多行长路径都能点开。
- 新增 `shifu web` 网页任务池、`shifu remote` 远程命令行与 MCP、后台读窗口按控件筛选，以及多个 Agent 各开工作区并行改动后一步合并。
- 0.3.7 及更早的包继续保留。

`shifu web` 的运行文件随 CLI 放在 `bin/web`，安装时一起复制（见包内安装说明）。

本包由 GitHub 云端从公开源码构建，临时签名、未公证；构建来源见包内 BUILD-INFO.json。

### 2026-11-18

- 后台读取窗口时可按控件类型、某个元素的子树或其上级筛选，只返回需要的那部分，长窗口读起来更快、更省上下文。用法见[电脑操作说明](COMPUTER-USE.md)。源码更新，下载包未重发。

- 侧栏底部用量行加入 Qwen：显示百炼 Token Plan 30 天额度的已用百分比（通过已安装的 `bl` 命令只读查询），悬停可看今天 Qwen Code 用掉的 token；查不到时保留上次的数字。源码更新，下载包未重发。

- 终端文件链接支持 URI 编码中文路径、Markdown／OSC 8 文件标签、引号或 Markdown 内的空格与括号，以及多行长路径；文件标签使用原有查看／默认程序／Finder 菜单，网页仍只打开一次。这是源码更新，既有下载包未包含。

- 新增 `shifu web`：几个 Agent 可同时在各自独立的无界面网页里查资料，同时开几个按本机空闲内存自动决定，满了排队，查完自己释放；加载慢或头部资源卡住的页面也能读到正文。用法见[网页任务池](WEB-POOL.md)。源码更新，下载包未重发。

### 0.3.7 预发布 · 2026-11-17

- 公开下载包现已包含 PR #25：原会话输入排队，以及按批次和回执显示成果、待核与停滞提示；App、CLI 和脚本配套提供。
- 保留后台窗口能力说明和严格模式限制；0.3.6 旧包继续保留。配置和用法见[后台托管说明](AUTOPILOT.md)。

### 2026-11-17

- Apple Silicon 0.3.6 预发布更新配套 App、CLI 与可选电脑操作组件，包含已合并的终端切换／输入响应、任务进度和会话状态改进。
- 新建 Claude、Codex、Kimi 会话直接获知 Shifu 自带后台窗口操作；指南说明后台截图用法及严格模式的保守限制。

- 当前源码支持给原有 Codex/Claude 会话追加持久输入，保留草稿、批准和未知发送边界，并区分写入终端与原生接收。
- 可选按回执记录本轮实际成果，在原任务下显示数量、成果待核和停滞提示；停滞会交回原总控调整，不把运行或完成自述当作达标。[配置说明](AUTOPILOT.md)。需配套更新 App/CLI；既有下载包和本机安装未随源码自动更新。

- 新增 Qwen Code / 百炼 Token Plan 入口，包含模型选择、会话恢复和状态回传；支持环境变量、本人准备的本地密钥文件或兼容密钥库。[设置](QWEN.md)。
- 补齐 `shifu workspace` 工作区接续与 `shifu resume` 退出会话恢复命令。Step 5 Preview 上下文为500000，两个 Flash 仍为128000，输出上限8192。以上为源码更新，既有下载包尚未更新。
- 每日分析可向已就绪的新 Codex 会话发送第一条指令；新增可选定时脚本，按缺失日期逐天补跑，忙时等待、未产出时有限重试。登录、目录信任和批准仍由本人处理。[配置方法](DAILY-ANALYSIS.md)。源码更新，现有下载包尚未包含。

### 2026-11-16

- Step 5 Preview 的上下文窗口提高到 50 万 token，两个 Flash 模型保持 12.8 万；更新 CLI 并重新载入会话后生效。现有安装包不会随源码自动更新。
- 新增可选[Chrome连接组件](CHROME-BRIDGE.md)：一次开启后按任务准确接入最多三个页面，支持后台原生表单和批准附件、释放保留页及全局暂停。源码模块单独使用Node入口，既有桌面下载包不随源码更新。
- StepFun Step Plan 独立模型和会话入口，支持退出后继续准确会话；另需 Node/Pi 和密钥设置。
- 后台托管受阻或完成时回访原总控；补齐人工接手保护、未知通知阻断、只读产物和图片元数据支持。
- 远程会话按 Task 分组，自动刷新保留焦点及收起状态；保留远程新建会话。
- 构建缓存采用8 GiB/3天默认值，失败构建也回收其他闲置缓存。新 Apple Silicon 预发布包含匹配 App/CLI 及托管脚本；未公证。

### 2026-11-15

- 新增每日分析常驻入口，公开版按手动请求汇总项目推进与阻碍；安全、云机和用量来源及定时任务需自行配置。远程会话可搜索并收起保留连接，终端链接避免重复打开；电脑操作新增严格后台模式。既有下载包未包含这些源码增量。

- 源码新增[轻量后台托管](AUTOPILOT.md)：按已审阅目标与截止时间跟进一至两个现有 Codex 会话，支持后台启动、只读查看和停止。新回复复用未变交付文件的完整内容，状态可查看实际文件读取与缓存次数；人工接手和未知发送会保留停止。未增加桌面按钮，既有预发布下载包未包含此脚本。
- 合盖运行被其他电源管理程序覆盖时，会响应系统设置变化并恢复本次保持；主动结束、定时到点、过热与低电保护继续生效。短暂读取失败会复核，持续异常仍安全暂停并保留原因；杯子菜单支持直接重试。[使用说明](STEAMCUP.md)。这是源码更新，既有预发布下载包尚未包含本次修复。

### 2026-11-14

- 新增 `shifu browser`：固定版本的官方 Playwright CLI，支持 DOM 快照、元素引用、iframe、标签页、截图和专用浏览器登录状态保留；已有 Chrome 通过本人授权的 CDP 或扩展显式连接。新增 Computer Use 安装脚本和 `doctor`，分别检查原生辅助程序及浏览器运行时。[浏览器使用说明](BROWSER-USE.md)。
- 恢复任务布局时清理已移到其他任务的旧会话标签，并立即保存修复结果，解决侧栏有 2 个会话、标签栏却有 3 个的问题。归属再次变化时，旧的待加入记录不会重新带回已移走的会话。新保存的布局记录会话归属，保留主动打开的跨任务视图；旧布局没有归属记录的跨任务标签需重新打开。
- 提供 Apple Silicon 远程预发布下载包，包含 App、匹配的 CLI 和中英安装说明，无需在使用端编译。
- 本地 Shifu 可经本人配置的 HTTPS 中继连接另一台 Mac，经远端批准后进入已有 Agent 终端，或选择远端项目和 Claude/Codex 新建会话；支持保存连接、撤销设备及断线不自动重发。
- 合盖偏好和侧栏用量随本次候选同步；点餐桥已移除。预发布包尚未公证；目标 Mac 首次启动、真实 Agent、跨国网络、原生中文与 iPhone 仍待实测。[安装与限制](REMOTE-RELAY.zh-CN.md)。

### 2026-11-13

- 应用图标更新为「方扣」：两个相扣的几何构件，深色底配白色图形。

### 2026-11-12

- Markdown 文件可以直接编辑、保存，支持 ⌘S、草稿恢复及文件冲突提示；拖标签到左右约三分之一处即可分屏。
- 标签点叉每次都可选「收起，继续运行」或「结束」；跨任务查看的会话仍留在原任务。
- 杯子菜单提供正常睡眠、保持运行、屏幕常亮、定时和合盖运行；包含低电量、过热暂停及异常退出恢复。[使用说明](STEAMCUP.md)。
- 手机网页可查看并回复电脑上已有的终端，支持中文输入和断线重连。可选本机服务需要单独安装，外网连接需配置私有网络。[安装说明](REMOTE.md)。
- 电脑操作新增 `shifu computer guide`，改进多窗口、系统选文件框和焦点检查；操作后可只返回变化的控件，动作结果不确定时保留回执。默认后台仍可能弹出应用自己的窗口。
- 新建任务支持 Antigravity；可选本机账号的模型和思考档位，并恢复原对话。点餐按钮可连接已有的本机点餐服务；本仓库不包含点餐服务及账号。

### 2026-11-11

- 电脑操作支持独立小输入窗口；按窗口 ID 或索引切换时会激活指定目标，临时前台读取后恢复原焦点窗口。附带可手动运行的 Finder/Safari 真实任务检查。

- Antigravity 额度监测：通过当前已登录的 `agy`（1.1.11+）读取[官方 `/usage` 报告](https://antigravity.google/docs/cli/commands/usage/)，底栏分 Gemini 与 Claude/GPT 显示已用周额度、5小时额度和重置时间，每5分钟刷新；失败会标明旧数据或不可用。无需 Shifu 保存账号凭据。

- 独立的 macOS 电脑操作：`shifu computer` 可读取窗口、截图、点击、输入、滚动和拖动，运行不依赖 Orca。需要给 Shifu 自有辅助程序授予系统权限；[安装与参数说明](COMPUTER-USE.md)。
- 控件可以按文字筛选、限制返回数量，等待目标文字出现；Safari 可显式选择短暂前台读取后切回。文件条件未满足会返回失败，控件赋值成功不等于文件任务完成。
- 项目经理可以选择 agent，查看当前对话状态并通过本地协作命令传话；搜索可查当前对话及其内容，侧栏可隐藏，支持上下分屏。
- 底栏显示额度与进程占用，杯子按钮控制保持运行或保持屏幕开启；退出后释放保持唤醒。文件标签支持 HTML、音视频预览。

Finder 的独立改名输入框现已可读取、输入并提交；操作结果仍应核对文件路径。浏览器后台可能只有工具栏，等待文字时应选正文中的明确片段；目前没有 DOM 操作通道。
