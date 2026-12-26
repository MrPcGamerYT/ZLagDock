# Roadmap

Where Z LAG Dock is heading. It's a list of intentions, not promises: there are no dates, and things
move as we learn. What already shipped is in the [changelog](CHANGELOG.md).

Missing something? [Open an issue](https://github.com/MrPcGamerYT/ZLagDock/issues). Want to build one of
these? Say so in its issue first and read [CONTRIBUTING.md](CONTRIBUTING.md).

| | |
| --- | --- |
| **Planned** | We want it and know how to do it |
| **Exploring** | Promising, but it has to prove itself first |

## Planned

- **Signed releases.** So Windows knows who Z LAG Dock comes from and stops warning about it
  ([how](README.md#code-signing)). Waiting for the project's approval.
- **The keyboard in every panel.** Widget panels in the Islands design can't be used with the
  keyboard alone yet.
- **Z LAG Dock's own settings in the Start search.** Type "hide the bar" in Z LAG Dock's Start menu and go
  straight to that option, next to the Windows settings it already finds.
- **Smoother panels on 4K displays.** The biggest widget panels still take longer to draw than a
  fast 4K display allows.

## Exploring

### Animations moved by Windows (DirectComposition)

Today the processor draws every panel. Windows then slides and fades the finished ones without a
redraw: Start, the menus, the folders, the previews, the widgets' panels, the volume indicator and
the bar itself when it hides.

With [DirectComposition](https://learn.microsoft.com/en-us/windows/win32/directcomp/directcomposition-portal)
Windows can also scale and clip by itself the panel the processor already drew, and move it without
Z LAG Dock taking part in each step. In a first test
Z LAG Dock's side of it did no work while the panel moved and took about 2 MB, without loading the
graphics card's driver. Drawing everything on the graphics card instead would cost tens of MB, all
day. Shapes that morph, like a panel pouring out of its island, and what keeps changing inside a
panel would still be drawn as today.

The bar's real glass already works on the graphics card. The blur costs next to nothing; the liquid
effect costs a little while something moves behind it, and uses parts of Windows that aren't
documented.

**How we'll find out**

1. ~~Let Windows slide and fade the panels that are still redrawn for it.~~ Done, with no new
   technology.
2. Try DirectComposition on one of the big ones, beside today's drawing. The small ones (menus, the
   volume indicator) have little left to gain.
3. Measure both on the same PC, Windows' own compositor included: at rest, opening and closing. On a
   dedicated and on an integrated graphics card, at 1080p and 4K.
4. Decide with the numbers. If it doesn't pass, today's drawing stays.

**What it has to pass**

| | Needed |
| --- | --- |
| Processor | Clearly less while something moves, and still 0 % at rest |
| Graphics card | Nothing at rest, and no noticeable use while a panel opens |
| Memory | No more than today, graphics memory and Windows' compositor included |
| Fluidity | Every frame on time at 240 Hz, and at 4K |
| Look and clicks | The same shapes and transparency; clicks still go through the empty parts |
| Where it runs | Windows 10 and 11, without a dedicated graphics card too |
