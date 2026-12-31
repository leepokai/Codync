---
description: Read when changing the phones' drawer (how its page moves, which swipes are its own, the bar over its list), or when asking why its rows keep their places while it is open.
---

# Phone navigation

How the iPhone and Android apps are moved around in, one section for each part as it is built. What comes next: [the plan](../../plans/phone-navigation.md).

## The drawer

A list lies under the page at its left. A swipe to the right on the page moves it aside, and so does the button at its top left (`DrawerButton`), two lines with the [dot](../notification-dots.md) of what the drawer lists beside what the page shows. Code: `Drawer` says where the page stands, `DrawerStage` draws both and `DrawerSwipe` hears the finger (`Drawer/` in `CodyncUI` on iPhone, files of the same names in the Android app). No screen has one yet: the bot list moves into it with the plan's part *Bots opens on the last chat*, and until then only its tests open it.

- **The page** moves as a whole, round at its left corners (50, close to the phone's own) under a veil of `fieldStrong` that comes with it: no shadow, which would be drawn again at every step. The drawer is 354 wide, or 44 less than a narrow screen: a tap on what is left of the page closes it.
- **The swipe** counts once it is clearly more across than down (1.15 times), and is judged by where it would come to rest (its place plus 0.42 of its speed), never by a speed it must reach. Past its end the page gives only a little. A finger takes over a page on its way, and the spring that ends a swipe (0.36 s, no bounce) starts at the finger's speed.
- **Whose a swipe is.** A table or a block of code scrolled along takes it until it is back at its start, but from the 24 points at the screen's edge it is always the drawer's. A sound's bar (`keepsSwipes()`), a slider and words being edited keep theirs. Over a tab's first page a swipe is Back. On Android both edges of the screen are the system's own Back (with its three buttons they are the drawer's too), a finger that rests as long as touch and hold lifts what is under it instead, and what scrolls sideways uses `scrollsAcross`, which a lint rule asks for.
- **Rows stay where they are while it is open** (`HeldRows`): a new message or another status changes what a row says, and its place at the next opening. What the user does (drag, pin, fold, filter, search) shows at once, and so does a row that comes or goes. Why: a finger lands a moment after the eye picked the row, and hit the one that slid under it.
- **Its bar** (`DrawerHeader` on iPhone) has the account, the title over a line about the list, and its buttons on one glass. Ours: the system's bar drops the title in this width. A search (`SearchBox`) takes the bar's place, and the list the whole screen.
- **What moves by itself rests while the drawer is closed** (`standsStill`, `LocalStandsStill` on Android): a list laid out under the page would go on drawing its avatars.
- **Back on Android** closes a menu, then a search in the drawer, then the drawer, then the page on top.

`drawer_used` says what opened it and what closed it ([events](../../reference/analytics-events.md)).
