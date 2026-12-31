---
title: "Site controls"
description: "Block ads and trackers, set permissions and zoom per site, and hide page elements."
date: "2026-12-01"
---

Decide how each website behaves: what it can block, what it can ask for, and how big it looks.

## The Site Controls panel

Click the **Site Controls** button (the sliders icon) in the address bar. The panel shows, for the site you're on:

- **Quick actions**: **Share…**, **Copy Clean Link** (the link without trackers), **Find on Page**, and **Picture in Picture** or **Cast…** when the page has video.
- **Extensions**: every extension running in the window. Click one to use it, right-click it to pin it to the toolbar or manage it, or click **Manage** to open your extension settings.
- **Settings for this site**: **Block Ads & Trackers**, the permissions you've set or that are in use (camera, microphone, sound and more), **Zoom**, and **Site Settings…** for everything else.
- **Connection**: whether the connection is **Secure**, **Not Secure** or a **Local Page**. Click it for certificate details.

Click **More Site Controls** for the rest, including **Clear Cookies and Site Data…**.

## Ad and tracker blocking

Ardia includes uBlock Origin, so ads and trackers are blocked from the first launch. Its filter lists update on their own.

Turn each kind of blocking on or off in **Settings › General › Content blocking**:

- **Block ads**
- **Block trackers**
- **Block cookie banners**

### Turn blocking off for one site

If a site doesn't work right, open **Site Controls** and turn off **Block Ads & Trackers**. That also covers the site's subdomains.

To block on that site again, either turn it back on in Site Controls, or go to **Settings › General › Content blocking › Filter lists** and click **Block Again** next to the site under **Sites without blocking**.

### Choose filter lists

**Settings › General › Content blocking › Filter lists** shows the lists uBlock Origin uses, grouped as **Ad blockers**, **Trackers**, **Malware and scams**, **Cookie banners**, **Annoyances** and **Regional blockers**. Turn on the ones you want.

Under **Your lists**, you can add a filter list by its web address, in Adblock Plus or uBlock Origin format (Mac and Linux).

## Hide an element on a page

Something on a page you never want to see, like a banner or a sidebar?

:::steps
### Pick it [!toc]

Choose **View › Hide Element…** or press <kbd>⇧</kbd> <kbd>⌘</kbd> <kbd>H</kbd>, then click the part of the page to hide.

### It stays hidden [!toc]

It stays hidden on every visit, subdomains included.

### Bring it back [!toc]

Go to **Settings › General › Content blocking › Filter lists**, find it under **Hidden elements** and click **Show Again**.
:::

## Permissions

Sites ask before they use your camera, microphone, location, notifications and more. Your answers are saved per site, in each profile.

To review or change them, go to **Settings › Profiles**, pick the profile, then open **Site settings**:

- **All sites** holds defaults that apply in every profile:
  - **Block autoplay on every site**: stops videos from playing on their own, except on sites you allow in Site Controls. Chromium tabs only.
  - **Block requests to send notifications**: sites that ask are blocked. Sites you already allowed keep sending them.
- **Sites** lists every site you allowed or blocked something for in this profile. Pick one to change its permissions (such as **Camera**, **Microphone**, **Location**, **Notifications**, **Pop-ups and redirects**, **Sound**, **Autoplay** and **Clipboard**), **Reset Permissions**, or **Clear Site Data**.

You can also change a site's permissions right from **Site Controls**, or choose **Site Settings…** there to see all of them.

## Zoom

| To | Do this |
|---|---|
| Zoom in | <kbd>⌘</kbd> <kbd>+</kbd> |
| Zoom out | <kbd>⌘</kbd> <kbd>-</kbd> |
| Back to actual size | <kbd>⌘</kbd> <kbd>0</kbd> |

Ardia remembers the zoom level for each site. You'll find the **Zoom** control in Site Controls, and every saved level under **Site settings › Zoom levels**.

To stop <kbd>⌘</kbd>-scroll from zooming pages, turn off **Settings › Advanced › Zoom pages with ⌘-scroll**.

On Linux and Windows, use <kbd>Ctrl</kbd> instead of <kbd>⌘</kbd>.

## Clear a site's cookies and data

Open **Site Controls**, click **More Site Controls**, then **Clear Cookies and Site Data…**. This signs you out of that site in the current profile.

## Video that won't play (Mac)

Some streaming sites use protected video that Chromium can't play. On the Mac, Ardia can open those pages in WebKit, the engine Safari uses:

- Choose **View › Open Page in WebKit**, or right-click the tab.
- In **Site Controls**, the **Opens in** row remembers the engine for that site.
- **Settings › Advanced › Offer WebKit when a video won't play** makes Ardia offer the switch for you.

WebKit pages follow the same ad blocking switches, lists and trusted sites as the rest of Ardia.
