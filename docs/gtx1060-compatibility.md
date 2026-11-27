# GTX 1060 compatibility progress

Target hardware is a GTX 1060 3 GB on Windows 10. Baseline checkout was
`0a43566` with local Agility SDK changes.

## Graphics

The public cool_fox README and launcher still require Shader Model 6.6 and
mesh shaders. Its RTX residency preset overlaps with the local launcher.
Startup now reports the selected D3D12 device's mesh shader tier, its
reported shader model up to 6.6, and its DXGI local and shared memory budgets
when available. See `crates/victory-gpu/src/host.rs`.

VIctory currently rejects unsupported mesh pipelines and drops their
dispatches. To test a fallback, start with the synthetic triangle in the
shader emitter tests. A compute shader can expand the mesh output to
vertex and index buffers for an indirect indexed draw. Compare output
against the native mesh path on capable hardware, including per-primitive
attributes and output counts, before attempting larger scenes.

## Stability and regression

The supplied baseline log shows a CPU access violation after D3D12 device
creation. Symbols from the existing diagnostics executable point to the
frame recorder's command-list close hook. The first comparison run should
leave `VICTORY_RECORD` unset to isolate capture from graphics startup.
The baseline provides no evidence that a mesh dispatch failed or that the
system exhausted VRAM. The current texture budget policy reserves up to
3,072 MiB for render targets. Capture the actual DXGI budget and track
render-target allocation before tuning that allowance.

From a checkout accessible to Cargo, run the synthetic replay tests without
a title or game data:

```powershell
cargo test --offline --locked -p victory-gpu --features diagnostics --test replay
```

Native mesh coverage is conditional on adapter support. The diagnostics
check compiled successfully using an explicit workspace-member list in a
temporary manifest edit. The synthetic GPU replay test ran on the default
adapter, reported a 2,520 MiB local memory budget, and completed frame
capture. Its replay image differed from the presented image (12.6 dB PSNR),
so the parity test failed. Baseline parity without the recorder Close
change has not been measured. Git could read the current branch and diff,
but branch creation failed when writing under `.git/refs`.

## Main-menu milestone

The frame recorder Close hook now restores the command-list wrapper
before reading recorder state, matching the established Reset behavior.
The optimized application build hit an access violation in rustc. An
unoptimized diagnostics build completed and passed a CLI smoke test.

With `VICTORY_RECORD` unset, Series S cleared the earlier startup crash
and presented frames, but plane zero was visually black at frame 2,048.
The patched diagnostics build reported mesh tier 0, Shader Model 6.6,
and an initial local budget of 2,520 MiB.

Series X reached the profile screen and showed its account-picker
controls. Use `--console series-x` for menu runs. Series X is already
the CLI default. Menu trials used temporary save and shader-cache
directories. The scripted Enter test progressed through the first-run
artwork and logo. The extended run reached the Navigation Experience
first-run setup screen by frame 1,750, with the minimap selection and
Continue controls visible. That screen was still visible at frame
2,800. The run was presenting at 30 fps when stopped after 110 seconds,
before completing first-run setup.

To start a manual Series X check from the checkout, set `$exe` to the
full executable path and run:

```powershell
$env:VICTORY_RECORD = $null
$env:VICTORY_PRESENT_PLANE = $null
$env:VICTORY_GAME_DIR = Split-Path -LiteralPath $exe
.\target\diag\victory.exe run $exe --execute --console series-x
```

Upstream PR #211 describes a separate Series S black-menu case and
fixes it by compositing multiple PresentX planes. VIctory's diagnostics
build now logs the number of planes and can preview a single alternate
plane with `VICTORY_PRESENT_PLANE=1`. The two-plane Series S run showed
the profile controls on plane one. A single-plane preview is useful for
diagnosis. Full compositing remains to be implemented.

https://gf.openbay.app/greyfinch/VIctory/issues/211

## Startup frame pacing

Four 24-second Series X trials used the same shader-cache directory,
fresh save directories, and no frame capture or scripted input. The
first run without texture no-wait logged a 3.4 fps sample. The three
subsequent runs, two with no-wait enabled and one with it disabled,
logged samples around 30 fps. Reversing the order did not reproduce a
benefit attributable to the texture setting. Keep the existing default.

In the earlier startup log, a 5.4 fps sample spent about 186 ms per
frame with negligible GPU time. Those measurements cover startup only.
Use one reusable shader-cache directory for repeated measurements so
each launch does not deliberately start with a fresh VIctory cache.

## Series X loading profile

Use `scripts/play-series-x.ps1 -Exe $exe` to launch with warning-level
logs, asynchronous presentation, and capture disabled. The launcher
uses the caller's save and shader-cache configuration.

Four 21-second startup runs per comparison used a shared warm cache,
fresh save directories, no captured frames, and the per-present debug
event for measurement. With regular info logs the two p95 frame times
were 43.3 and 98.6 ms. With warning-level logs they were 41.1 and 40.5 ms.
With quiet logging, synchronous submission measured 45.7 and 47.4 ms
p95, and asynchronous presentation measured 43.9 and 41.1 ms p95.
Multi-second gaps persisted in both configurations. The Series X setup
follow-up presented at around 30 fps. These comparisons do not cover
loading a saved game or streaming the world.

## First-run progress beyond Navigation Experience

A Series X run using a temporary save reached Brightness, Finish Setup,
Legal Notices, and the Rockstar Games Legal Terms & Policies screen.
The setup screens generally presented near 30 fps. During the run
with frame screenshots enabled, the terms screen was sampled at
27 fps. No unhandled crash or D3D12 device removal was logged up to
that point. The run stopped at the consent prompt, so world entry and
in-game performance remain unverified.

## Visible loading-spinner test

After the user reached the spinner in the visible Series X run,
VIctory stayed responsive and advanced from present token 4,195 past
7,788 while the meter held around 21 draws per frame. The log
reported texture uploads waiting for memory, with no device removal
or unhandled exception during observation. World entry is unverified.

A similar upstream report on an RTX 5060 attributes its spinner to
refused compute shaders. That report and upstream PR #189 make Wave64
compute translation a candidate to test on Pascal. The local log does
not establish the same cause.

https://github.com/Belobug/VIctory-Belobug-AMD/issues/9
https://github.com/Marvisak/VIctory/pull/189

## Wave64 ruled out for the spinner; the run ends in a wait

A diagnostics build (`cargo build --offline --locked --profile diag -p victory
--features diagnostics`, 2m07s, exit 0) with the local Agility SDK exports
(`D3D12SDKVersion` / `D3D12SDKPath` in `apps/victory/src/main.rs` and
`apps/victory/build.rs`) still in place was run on the GTX 1060 3 GB with
`--console series-x`, `VICTORY_LATE_WAIT=3`, no capture, and a temporary copy of
the title data. Info-level logs are needed for this: a stalled run at
`VICTORY_LOG=warn` prints nothing at all.

At the loading screen the run presented 30.0 fps and stayed there. Over 90 s:

* draws fell from 13 to 3 a frame, and every line said `dropped 0 without a
  host pipeline (0 being made)`;
* no `shader does not translate` and no `host pipeline refused` lines at all,
  with a cold shader cache (11 shaders translated in the whole run);
* `the card about 5% busy by this count`: nothing of ours queued 31.5 ms of
  each 33.3 ms frame;
* textures picked by index reached 2,738 uploaded (274 MB) and then stopped,
  0 waiting; the streaming log (`VICTORY_DSTORAGE_LOG`) showed 116 files opened,
  and the last requests sampled were done in the same millisecond they were
  enqueued;
* the card's own memory: budget 2,361 MB, in use 2,187 MB; the PC's shared with
  the card: 841 MB in use. Tight, but no texture was waiting for room.

`VICTORY_STACKS=60,120` dumped 115 threads twice: none was running, none was in
a socket, media or input call, and the seven `victory-pipelines-*` threads were
idle. The title is waiting for a signal, not translating shaders and not short
of memory.

Device methods 0x1c8 and 0x218 stay unimplemented here (16,384 and 2,048 calls
in one run). The playable AMD fork leaves both unimplemented as well and reaches
the world, so they are not the loading blocker:
https://github.com/Belobug/VIctory-Belobug-AMD

That fork's README is worth reading before the next trial. It says the first
launch after a build translates every shader and builds about 2,500 pipelines,
and that "the loading screen can stay frozen, with sound, for minutes"; it runs
with `VICTORY_PRESENT_TARGET=1x1:1`, `VICTORY_HAIR=1` and a skip list of the
distant trees' imposter pipelines. Its loading-path fixes (textures that shaders
write read back to title memory, a slot shown only after its upload ran) are
already in this tree: `VICTORY_TEXTURE_BACK` is on by default and
`VICTORY_SHOW_AFTER` is the switch for the second.

The diagnostics build now prints, at warning level and only when work is held
back, one line every five seconds: draws and dispatches dropped a frame, the
pipelines being made, the four most common drop reasons, and the DXGI budget
and use (`crates/victory-gpu/src/host.rs`, `Meter::frame`). The drop reasons are
also taken per five-second line now instead of per second, so a line counts what
it reports.

Reproduction in a visible window, with a temporary copy of the data folder:

```
set VICTORY_GAME_DIR=<the title's folder>
set VICTORY_DATA_DIR=C:\Users\Xavier\AppData\Local\victory\data-spinner
set VICTORY_CACHE_DIR=C:\Users\Xavier\AppData\Local\victory\cache-series-x
set VICTORY_LOG=info
set VICTORY_LATE_WAIT=3
target\diag\victory.exe run "%VICTORY_GAME_DIR%\game_scarlett_master.exe" --execute --console series-x
```

## The 3 GB wall: textures waiting for room

The NVIDIA launcher of https://github.com/DoubleGhosty/cool_fox sets a switch
list this tree already implements (`VICTORY_TEXTURE_NO_WAIT=1`,
`VICTORY_RELAY=2`, `VICTORY_WIDE_BACK=1`, `VICTORY_CARD_REHASH_RUNS=1`,
`VICTORY_JOIN_COPIES=1`, `VICTORY_INDIRECT_WINDOW=1`, `VICTORY_RELAY_COPY=1`,
`VICTORY_CARD_STEPS=2`, `VICTORY_INDIRECT_BATCH=2`, `VICTORY_MAP_THREADS=1`,
`VICTORY_CARD_AWAKE=1`, `VICTORY_SHOW_AFTER=1`, `VICTORY_AMBIENT=constant:0.8`,
`VICTORY_TEXTURE_GUARD=0`, `VICTORY_THIN=0`, `VICTORY_JOIN_PARTS=0`,
`VICTORY_LIBRARY_STORE_LATER=1`, `VICTORY_PIPELINE_WAIT_MS=0`,
`VICTORY_UPLOAD_AHEAD=1`, `VICTORY_LEVELS_ON_DEMAND=1`,
`VICTORY_CARD_BUFFERS_MIN_KB=64`). Run with that list, Series X, the reported
warning reproduces: `textures picked by index: 1807 uploaded so far (375 MB),
400 waiting`, rising to 1,350 waiting on a card at 2,128 MB of a 2,306 MB budget.

The cause is in `crate::resource::room`: past `texture_floor_bytes` (budget / 4,
576 MB here) a host copy of a texture may be made only while

    used - pool::texture_room() + shadow::card_room_kept() + targets_room_kept()
        < budget / 100 * room_percent()

and `targets_room_kept()` reserves `VICTORY_CARD_ROOM_FOR_TARGETS_MB`, **3,072 MB
by default — more than this card's whole budget**. The sum is therefore always
over the line once the floor is passed, and the queue is refused for good. On
cards this small that default cannot hold; the queue needs a reservation that
fits the budget.

With the reservation removed (`VICTORY_CARD_ROOM_FOR_TARGETS_MB=0`), the room
share raised (`VICTORY_TEXTURE_ROOM_PERCENT=95`) and the fork's low-VRAM tuning
(`VICTORY_CARD_BUFFERS_MIN_KB=4096`, `VICTORY_CARD_BUFFERS_MB=256`,
`VICTORY_D3D12_BACKGROUND=0`), the same scene went from 1,350 waiting to 44, the
card settled at 2,188 MB of 2,306, and the loader stopped asking for more after
359 MB of textures.

Series S with the same switches, presented through plane one
(`VICTORY_PRESENT_PLANE=1`, since plane zero is black there), streams far
further: 5,766 textures (1,343 MB) uploaded with 3,061 still waiting, the card at
1,850 MB of 2,216, still at 30 fps and 8-10 draws a frame. That is the most
headroom any run has had here, and the queue is still the limit: the title is
waiting for textures, and this card cannot hold the set it asks for.

What has not been shown: entry into the world on this machine. The next lever is
a smaller working set (Series S is one; a smaller output size would be the
other), or an eviction policy that can run the loading set through 3 GB without
making the title wait, which is a change to `crate::resource::room` and the
texture pool rather than a switch.

## Series S: both planes in one picture

`--console series-s` presents two planes (`PresentX`, 2 planes in every frame
observed here): plane 0 is the 3D scene at 1920x1080, black while the title is
in its menus, and plane 1 is the UI and HUD at 3840x2160 with premultiplied
alpha. The diagnostics build showed one plane at a time, so the window was
either all black (plane 0 during the menus) or without the picture (plane 1
during gameplay), which is the same wall upstream's PR #211 removed.

`crates/victory-gpu/src/host/composite.rs` draws them together, as that patch
does: the swap chain takes the first plane's size, the first plane is drawn
opaque over the whole back buffer by a full-screen triangle, and each plane
after it is blended over it with `ONE`, `INV_SRC_ALPHA`. The sampler lives in
a sampler heap of its own (a sampler in a CBV/SRV heap is refused, and one
`StaticSampler` per table is not allowed next to other ranges). The present
path uses it only when a present has two or more planes, so a Series X run
keeps the single-plane copy it had.

Measured here, Series S with the low-VRAM switch set from the previous
section: `presenting to a window width=1920 height=1080` becomes a 1920x1080
composed window, the picture is drawn every present (no fallbacks in the log),
30 fps at 8-10 draws a frame in the menus, the card at 1,803 MB of a 2,330 MB
budget, and the run stays up.

Two limits worth knowing: a composed frame is not read back, so the
black-frame probe and `VICTORY_CAPTURE` do not see it, and the frame-rate panel
is not drawn over it (it is a copy into the back buffer, which a composed
frame keeps as its render target). `VICTORY_COMPOSITE=0` puts the window back
to showing a single plane.

## Where a 3 GB card's memory goes in the prologue

With the compositor in, the Series S run reaches the prologue: the player is in
the world, geometry, trees and buildings draw, subtitles run, and the frame rate
is 1 fps. The memory line (`VICTORY_CARD_ACCOUNTING=1`, "memory, what holds it")
and the frame line attribute that frame, and two of the three holders were being
sized by this layer rather than by the title.

Windows of title memory, on the 4 MiB grid, were the largest: 745 windows held
3,200 MB while every byte ever asked for in them lay within about 1.6 GB, because
a window is the whole 4 MiB cell however little of it the title reads.
`VICTORY_WINDOW_KB=256` with `VICTORY_WINDOW_TAILS=1` takes the same run to
3,460 windows holding 1,141 MB (2 MB of it in cells the title never touched), and
the card's in-use total from 4,544 MB to 3,623 MB. A finer grid does not divide
the total linearly: the number of windows rises about as fast as their size
falls, because distinct asks land in distinct cells.

Textures were the second: `VICTORY_TEXTURE_NO_WAIT=1` together with
`VICTORY_LEVELS_ON_DEMAND=1` uploads without asking for room, so no texture cap
binds. That run reached 4,216 MB of textures and 5,113 MB in use against a
2,384 MB budget. Leaving both switches off returns the texture load to the
`room()` gate: 1,208 MB of textures, 20,471 still waiting, 3,623 MB in use. A
run with `VICTORY_TEXTURE_BUDGET_MB` and with `VICTORY_TEXTURE_ROOM_PERCENT`
(further caps on the same gate) changed nothing while the no-wait set was on,
which is the same finding from the other side.

Under budget is what has not been reached yet: 3,623 MB against 2,384 MB keeps
WDDM paging every frame, and the frame line shows it — 958 to 1,047 ms a frame,
of which 715 to 788 ms is "on the GPU" (eviction and re-upload, not work),
529 to 560 ms is copying back 46 MB, and 225 ms is preparing about 90 MB. Cutting
textures by 3 GB moved the frame rate not at all, which is the evidence that the
remaining overrun is not textures: our own allocations are 1,441 MB in 1,054,298
blocks (148 MB in 1,038,865 blocks under 4 KiB, 186 MB to 64 KiB, 173 MB to
1 MiB, 932 MB in 80 larger ones), windows add 1,141 MB and scratch 79 MB.

The two changes that would put the card under budget are code, not switches: cut
windows from one committed arena with suballocated views instead of one host
buffer per cell (most of the 1,141 MB and of the million small allocations), and
find what the 46 MB a frame of shadow writeback is copying, since that is 560 ms
of every frame on its own.

## Switches used for these runs

Series S, `--console series-s`, `VICTORY_LATE_WAIT=3`, recording off, and:

    VICTORY_TEXTURE_NO_WAIT=0 VICTORY_LEVELS_ON_DEMAND=0
    VICTORY_TEXTURE_ROOM_PERCENT=85 VICTORY_CARD_ROOM_FOR_TARGETS_MB=0
    VICTORY_WINDOW_KB=256 VICTORY_WINDOW_TAILS=1
    VICTORY_CARD_BUFFERS_MIN_KB=4096 VICTORY_CARD_BUFFERS_MB=256
    VICTORY_RELAY=2 VICTORY_WIDE_BACK=1 VICTORY_SHOW_AFTER=1 VICTORY_UPLOAD_AHEAD=1
    VICTORY_AMBIENT=constant:0.8 VICTORY_THIN=0 VICTORY_JOIN_PARTS=0
    VICTORY_PIPELINE_WAIT_MS=0 VICTORY_D3D12_BACKGROUND=0

`VICTORY_CARD_ACCOUNTING=1` adds the memory line the numbers above come from.
