# Design System — v2.1.0

## Breakpoints
sm 640 | md 768 | lg 1024 | xl 1280

## Tokens
```css
:root {
  --space-1:4px; --space-2:8px; --space-3:12px; --space-4:16px;
  --space-6:24px; --space-8:32px; --space-12:48px; --space-16:64px;

  --font-sans: 'Inter', system-ui, sans-serif;
  --text-xs:12px; --text-sm:14px; --text-base:16px;
  --text-lg:18px; --text-xl:20px; --text-2xl:24px; --text-3xl:32px;

  --radius-sm:6px; --radius-md:8px; --radius-lg:12px; --radius-full:9999px;

  --shadow-sm:0 1px 2px rgba(0,0,0,.05);
  --shadow-md:0 4px 6px rgba(0,0,0,.07);
  --shadow-lg:0 10px 15px rgba(0,0,0,.1);

  --color-primary:#2563EB; --color-primary-fg:#FFFFFF;
  --color-bg:#F8FAFC; --color-surface:#FFFFFF;
  --color-border:#E2E8F0; --color-text:#0F172A;
  --color-muted:#64748B; --color-danger:#DC2626; --color-success:#16A34A;

  --touch-min:44px;
}
```

## Logo placement

| Location | Desktop (≥1024) | Tablet (640–1023) | Mobile (<640) |
|---|---|---|---|
| Header | Dinas 32px + divider + School 40px + name | School 32px + name | School 28px + name (truncate) |
| Sidebar | Logo 32px top, full 256px | Collapse 64px icon-only | Drawer overlay |
| Login | Dinas + School 80–96px centered | 64–80px | 56–64px |
| /ujian | Minimal 24px (optional) or hidden | same | hidden |
| Favicon | 32×32 + 180×180 apple-touch | — | — |
| OG image | 1200×630 | — | — |

## Layout — Desktop header (co-branding)
```html
<header class="sticky top-0 z-40 h-16 border-b bg-[--color-surface] flex items-center px-4 gap-3">
  <a href="/" class="flex items-center gap-3 shrink-0">
    <img src="/brand/dinas.svg" alt="Dinas" class="h-8 hidden lg:block"/>
    <span class="hidden lg:block h-6 w-px bg-[--color-border]"></span>
    <img src="/brand/tenant/logo.svg" class="h-10"/>
    <span class="font-semibold text-[--text-lg] truncate max-w-[180px]">SMAN 1</span>
  </a>
  <nav class="hidden lg:flex items-center gap-1 ml-6">...</nav>
  <div class="ml-auto flex items-center gap-1">...</div>
</header>
```

## Layout — Mobile header
```html
<header class="sticky top-0 z-40 h-14 border-b bg-[--color-surface] flex items-center px-3 gap-2">
  <button class="p-2 -ml-2" aria-label="Menu" data-drawer-open>☰</button>
  <img src="/brand/tenant/logo.svg" class="h-8 shrink-0"/>
  <span class="font-semibold truncate text-[--text-sm]">SMAN 1</span>
  <div class="ml-auto flex items-center gap-0.5">...</div>
</header>
<nav class="fixed bottom-0 inset-x-0 z-40 h-16 border-t bg-[--color-surface] grid grid-cols-5 lg:hidden">...</nav>
```

## Sidebar (/guru, /admin)
- Desktop: 256px sticky left
- Tablet: collapse to 64px icon-only
- Mobile: drawer overlay

## Co-branding
Server injects `<style>:root{--color-primary:...}</style>` + `data-tenant` on `<html>`.

## /ujian rules
- No nav, fullscreen.
- Timer top-right, chunk progress below timer.
- Prev/next buttons ≥56px on mobile.
- Logo optional 24px or hidden.

## Accessibility
- Touch min 44px.
- Contrast 4.5:1.
- `focus-visible:ring-2`.
- `prefers-reduced-motion`.
