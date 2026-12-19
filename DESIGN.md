---
name: "AIAppsProxy — macOS Menu Bar Design System"
description: "Precision macOS menu bar utility design system for AI app and CLI proxy routing, combining crisp native-inspired surfaces with clear semantic status indicators."
---

## Overview

**AIAppsProxy** is a focused macOS menu bar utility built for developers and AI power users who route desktop AI clients (Claude Desktop, Codex, Antigravity) and terminal CLI tools (Claude Code, Codex CLI, Antigravity CLI) through dedicated proxy endpoints.

The interface follows a **Modern Technical Minimalism** direction inspired by native macOS system popovers and developer utilities. It prioritizes scannable status hierarchy, zero-truncation labels, immediate toggle control, and unambiguous semantic feedback for connection health, region mismatches, and shell environment integration.

## Colors

The palette pairs a crisp **Cobalt Blue** primary accent (`#004AC6` light / `#B4C5FF` dark) with cool-neutral macOS-inspired surfaces. Semantic `success` (emerald) and `warning` (amber-terracotta) tokens are reserved strictly for live proxy status, active toggles, region-mismatch alerts, and CLI configuration diagnostics.

```yaml
colors:
  light:
    primary: "#004AC6"
    on-primary: "#FFFFFF"
    primary-container: "#2563EB"
    on-primary-container: "#EEEFFF"
    secondary: "#495C95"
    on-secondary: "#FFFFFF"
    secondary-container: "#ACBFFF"
    on-secondary-container: "#394C84"
    tertiary: "#943700"
    on-tertiary: "#FFFFFF"
    tertiary-container: "#BC4800"
    on-tertiary-container: "#FFEDE6"
    success: "#15803D"
    on-success: "#FFFFFF"
    success-container: "#DCFCE7"
    on-success-container: "#14532D"
    warning: "#B45309"
    on-warning: "#FFFFFF"
    warning-container: "#FFEDD5"
    on-warning-container: "#7C2D12"
    error: "#BA1A1A"
    on-error: "#FFFFFF"
    error-container: "#FFDAD6"
    on-error-container: "#93000A"
    background: "#FAF8FF"
    on-background: "#191B23"
    surface: "#FAF8FF"
    surface-dim: "#D9D9E5"
    surface-bright: "#FAF8FF"
    surface-container-lowest: "#FFFFFF"
    surface-container-low: "#F3F3FE"
    surface-container: "#EDEDF9"
    surface-container-high: "#E7E7F3"
    surface-container-highest: "#E1E2ED"
    on-surface: "#191B23"
    surface-variant: "#DFE1F4"
    on-surface-variant: "#434655"
    outline: "#737686"
    outline-variant: "#C3C6D7"
    inverse-surface: "#2E3039"
    inverse-on-surface: "#F0F0FB"
    inverse-primary: "#B4C5FF"
    shadow: "#000000"
    scrim: "#000000"
  dark:
    primary: "#B4C5FF"
    on-primary: "#002A78"
    primary-container: "#2563EB"
    on-primary-container: "#EEEFFF"
    secondary: "#B4C5FF"
    on-secondary: "#182D63"
    secondary-container: "#33467E"
    on-secondary-container: "#A4B6F5"
    tertiary: "#FFB596"
    on-tertiary: "#581E00"
    tertiary-container: "#BC4800"
    on-tertiary-container: "#FFEDE6"
    success: "#4ADE80"
    on-success: "#052E16"
    success-container: "#14532D"
    on-success-container: "#DCFCE7"
    warning: "#FDBA74"
    on-warning: "#431407"
    warning-container: "#7C2D12"
    on-warning-container: "#FFEDD5"
    error: "#FFB4AB"
    on-error: "#690005"
    error-container: "#93000A"
    on-error-container: "#FFDAD6"
    background: "#11131B"
    on-background: "#E1E2ED"
    surface: "#11131B"
    surface-dim: "#11131B"
    surface-bright: "#373942"
    surface-container-lowest: "#0C0E16"
    surface-container-low: "#191B23"
    surface-container: "#1D1F27"
    surface-container-high: "#282A32"
    surface-container-highest: "#32343D"
    on-surface: "#E1E2ED"
    surface-variant: "#434655"
    on-surface-variant: "#C3C6D7"
    outline: "#8D90A0"
    outline-variant: "#434655"
    inverse-surface: "#E1E2ED"
    inverse-on-surface: "#2E3039"
    inverse-primary: "#0053DB"
    shadow: "#000000"
    scrim: "#000000"
```

## Typography

A compact, high-legibility three-role stack tailored for macOS popover density: **Red Hat Text** for titles and section headers, **Radio Canada Big** for UI labels and status copy, and **Source Code Pro** for proxy hostnames, ports, shell paths (`~/.zshrc`), and latency metrics.

```yaml
typography:
  headline-md:
    fontFamily: "Red Hat Text"
    fontSize: 18px
    fontWeight: 700
    lineHeight: 24px
    letterSpacing: -0.2px
  title-md:
    fontFamily: "Red Hat Text"
    fontSize: 14px
    fontWeight: 600
    lineHeight: 20px
    letterSpacing: -0.1px
  title-sm:
    fontFamily: "Red Hat Text"
    fontSize: 13px
    fontWeight: 600
    lineHeight: 18px
    letterSpacing: 0px
  body-md:
    fontFamily: "Radio Canada Big"
    fontSize: 13px
    fontWeight: 400
    lineHeight: 18px
    letterSpacing: 0px
  body-sm:
    fontFamily: "Radio Canada Big"
    fontSize: 12px
    fontWeight: 400
    lineHeight: 16px
    letterSpacing: 0px
  label-lg:
    fontFamily: "Radio Canada Big"
    fontSize: 13px
    fontWeight: 500
    lineHeight: 18px
    letterSpacing: 0px
  label-md:
    fontFamily: "Radio Canada Big"
    fontSize: 12px
    fontWeight: 600
    lineHeight: 14px
    letterSpacing: 0.5px
  label-sm:
    fontFamily: "Radio Canada Big"
    fontSize: 12px
    fontWeight: 500
    lineHeight: 14px
    letterSpacing: 0.1px
  mono-sm:
    fontFamily: "Source Code Pro"
    fontSize: 12px
    fontWeight: 500
    lineHeight: 16px
    letterSpacing: 0px
```

## Layout & Spacing

Designed for a **390px-wide macOS menu bar popover** with a strict 4px base grid. Grouped list cards use `12px` internal row padding and `16px` outer popover margins, with `16px` vertical rhythm between sections (`Программы`, `Терминал`, `Приложение`). App names and status badges never share a cramped single-line track that causes truncation.

```yaml
spacing:
  gutter-xs: 4px
  gutter-sm: 8px
  gutter-md: 12px
  gutter-lg: 16px
  gutter-xl: 24px
  page-margin: 16px
```

## Elevation & Depth

Tonal surface layering (`background` -> `surface-container-lowest` cards) paired with `1px` `outline-variant` hairline borders and subtle ambient shadows (`0 1px 2px rgba(0, 0, 0, 0.04)`). No heavy drop shadows or decorative gradients; interactive rows elevate via subtle `surface-container-low` hover states.

## Shapes

Native macOS popover geometry: `12px` (`md`) for grouped section cards and the active proxy summary card, `8px` (`DEFAULT`) for app icon badges and action buttons, and `9999px` (`full`) for status pills and toggle switches.

```yaml
rounded:
  sm: 6px
  DEFAULT: 8px
  md: 12px
  lg: 16px
  full: 9999px
```

## Motion & Micro-interaction

Immediate, tactile macOS feedback: toggle switches and hover highlights resolve in `120ms`, while status badge transitions settle in `180ms`. Respects `prefers-reduced-motion` and animates only `transform`, `opacity`, and color.

```yaml
motion:
  state-change:
    duration: 120ms
    delay: 0ms
    timingFunction: ease-out
  surface-enter:
    duration: 180ms
    delay: 0ms
    timingFunction: cubic-bezier(0.2, 0, 0, 1)
```

## Voice & Content Strategy

- **Tone of voice:** Direct, technical, calm. Every label states the exact system state or outcome (`Работает`, `Не та страна`, `Подключить в ~/.zshrc`, `Обновить службу`).
- **Capitalisation:** Sentence case for all row titles, buttons, and status pills; uppercase `11px` tracked labels for section headers (`ПРОГРАММЫ`, `ТЕРМИНАЛ`, `ПРИЛОЖЕНИЕ`).
- **Numbers & paths:** Latency (`42 ms`), active counts (`2/3`), and hosts (`proxy.example.com`) use `tabular-nums` or `Source Code Pro` monospace.

## Components

Component implementations live as individual HTML sticker sheet files in
`components/`. Each file contains the canonical, styled HTML components with
`<!-- COMPONENT: name -->` comment markers. Read each file before use.

- **Badge** → `@components/badge.html` — `badge-numeric`, `badge-dot`
- **Button** → `@components/button.html` — `button-primary`, `button-icon`, `button-with-icon`
- **Card** → `@components/card.html` — `card-elevated`, `card-action`, `card-interactive`, `card-interactive-2`
- **Toggle** → `@components/toggle.html` — `toggle-standard`, `toggle-label`, `toggle-description`
- **Typography** → `@components/typography.html` — `typography-display`, `typography-body`, `typography-label`
