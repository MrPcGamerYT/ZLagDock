# Roadmap

Where ZLagDock is heading. It's a list of intentions, not promises: there are no dates, and things
move as we learn. What already shipped is in the [changelog](CHANGELOG.md).

Missing something? [Open an issue](https://github.com/MrPcGamerYT/ZLagDock/issues). Want to build one of
these? Say so in its issue first and read [CONTRIBUTING.md](CONTRIBUTING.md).

| | |
| --- | --- |
| **Planned** | We want it and know how to do it |
| **Exploring** | Promising, but it has to prove itself first |

## Planned

- **Signed releases.** So Windows knows who ZLagDock comes from and stops warning about it
  ([how](README.md#code-signing)). Waiting for the project's approval.
- **The keyboard in every panel.** Widget panels in the Islands design can't be used with the
  keyboard alone yet.
- **ZLagDock's own settings in the Start search.** Type "hide the bar" in ZLagDock's Start menu and go
  straight to that option, next to the Windows settings it already finds.
- **Smoother panels on 4K displays.** The biggest widget panels still take longer to draw than a
  fast 4K display allows.

## Exploring

### Animations moved by Windows (DirectComposition)

Today the processor draws every panel. Windows can already slide or fade a finished one without a
redraw (the bar hides that way), but Start, the menus and the volume indicator are still drawn again
for every frame of their entrance.

With [DirectComposition](https://learn.microsoft.com/en-us/windows/win32/directcomp/directcomposition-portal)
Windows can move, scale, fade and clip by itself the panel the processor already drew. In a first test
ZLagDock's side of it did no work while the panel moved and took about 2 MB, without loading the
graphics card's driver. Drawing everything on the graphics card instead would cost tens of MB, all
day. Shapes that morph, like a panel pouring out of its island, and what keeps changing inside a
panel would still be drawn as today.

The bar's real glass already works on the graphics card. The blur costs next to nothing; the liquid
effect costs a little for as long as it's on, and uses parts of Windows that aren't documented.

**How we'll find out**

1. Let Windows slide and fade the panels that are still redrawn for it. No new technology.
2. Try DirectComposition on one of the big ones, beside today's drawing. The small ones (menus, the
   volume indicator) are quick to draw already: there's little to gain.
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
