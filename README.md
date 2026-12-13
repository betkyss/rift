<div align="center">

# rift
  <p>rift is a tiling window manager for macOS that focuses on performance and usability. </p>
  <img src="assets/demo.gif" alt="Rift demo" />

  <p>
    <a href="https://github.com/acsandmann/rift/actions/workflows/rust.yml">
      <img src="https://img.shields.io/github/actions/workflow/status/acsandmann/rift/rust.yml?style=flat-square" alt="Rust CI Status" />
    </a>
    <a href="https://github.com/acsandmann/rift/commits/main">
      <img src="https://img.shields.io/github/last-commit/acsandmann/rift?style=flat-square" alt="Last Commit" />
    </a>
    <a href="https://github.com/acsandmann/rift/issues">
      <img src="https://img.shields.io/github/issues/acsandmann/rift?style=flat-square" alt="Open Issues" />
    </a>
    <a href="https://github.com/acsandmann/rift/stargazers">
      <img src="https://img.shields.io/github/stars/acsandmann/rift?style=flat-square" alt="GitHub stars" />
    </a>
    <a href="https://matrix.to/#/%23rift:matrix.org">
      <img src="https://img.shields.io/matrix/rift%3Amatrix.org?style=flat-square" alt="Matrix" />
    </a>
  </p>
</div>

## features
- multiple layout styles
  - tiling (i3/sway-like)
  - scrolling columns (niri-style)
  - binary space partitioning (bspwm-like)
  - stack (accordion)
  - master-stack (dwm-like)
  - floating (independent window frames with optional stacks)
- menubar icon that opens a menu for switching workspaces, changing layouts, and accessing quick rift controls <details> <summary><sup>click to see the menu bar icon</sup></summary><img src="assets/menu_menu.png" alt="Rift menu bar icon" /></details>
- save and restore layouts from the menu bar or CLI, with reusable layouts listed from a configurable folder <details> <summary><sup>click to see the menu</sup></summary><img src="assets/menu_layouts.png" alt="Rift menu for restoring layouts" /></details>
- niri-style mission control for viewing workspaces and dragging windows between them <details><summary><sup>click to see mission control</sup></summary><img src="assets/mission_control_demo.gif" alt="Rift Mission Control view" /></details>
- focus follows the mouse with auto raise
<!-- - drag windows over one another to swap positions -->
- does **not** require disabling SIP
- handles native macOS tabs (in Finder, Terminal, etc.)
- performant animations <sup>(as seen in the [demo](#rift))</sup>
- trackpad gestures for switching workspaces<sup>(just like native macOS)</sup> and resizing/moving windows
- hot reloadable configuration
- mach port based IPC for communicating with rift from <a href="https://rift.software/ecosystem/plugins/">third-party programs</a> (sketchybar, etc)
- works with "Displays have separate Spaces" enabled (unlike all other major WMs)

## quick start
Get up and running via the docs:
<br>

[<kbd><br>config<br></kbd>][config_link]

[<kbd><br>quick start<br></kbd>][quick_start]
<br>

## fullscreen and floating windows

The `toggle_fullscreen` and `toggle_fullscreen_within_gaps` commands slide
the other tiles out of view on the same display. Toggle again to restore
the split. Closing the expanded window also reveals its neighbors.

Set `floating_previews = true` under `[settings.layout]` to keep covered
floating windows visible over tiles, including during Rift fullscreen.
Grant Screen Recording to Rift with `rift --request-screen-recording`
and restart Rift if macOS asks. This option is off by default.

When a tile covers a managed floating window on the active workspace,
Rift shows a live preview of that window at up to 30 fps. Keyboard focus
stays in the tile. The first click on the preview brings up the original
window. Click again to use a control in it. The preview closes when
the original is back in front or you leave the workspace. Rift does not
write frames to disk. Windows that macOS prevents from being captured
keep their normal system stacking order.

## restarting rift

Quit Rift from the menu bar or run `rift-cli execute save-and-exit` to save the layout.
A normal launch restores surviving windows to their previous workspaces, even if
their titles changed. Windows opened while Rift was off start on workspace 1
unless an explicit placement rule applies. Windows opened after launch follow
the usual active workspace and app rules. A force quit may leave an older snapshot.

Use `rift --fresh` to skip restoration for one launch. Existing `--restore` launch
commands still work.

## community

Join [#rift:matrix.org](https://matrix.to/#/#rift:matrix.org) for discussion, support, and development.

## support

If rift is part of your daily workflow, consider [sponsoring its development](https://github.com/sponsors/acsandmann).

## motivation
Aerospace worked well for me, but I missed animations and the ability to use fullscreen on one display while working on the other. I also prefer leveraging private/undocumented APIs as they tend to be more reliable (due to the OS being built on them and all the public APIs) and performant.
<sup><sup>for more on why rift exists and what rift strives to do, see the [manifesto](manifesto.md)</sup></sup>

<!---------------------------------------------------------------------------->

[config_link]: https://rift.software/reference/configuration/
[quick_start]: https://rift.software/quick-start/
