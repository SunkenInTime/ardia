---
title: "Ardia on your phone"
description: "Get Ardia on iPhone and Android, sync it with your computer, and use its phone-only features."
date: "2026-12-01"
---

Take your tabs with you: Ardia runs on iPhone and Android, and both apps sync with Ardia on your computer.

## Get the app

:::tabs
::tab[iPhone and iPad]
Ardia for iPhone is in beta on TestFlight. Open [ardia.dev/downloads](https://ardia.dev/downloads) on your iPhone and tap **Join TestFlight**. On an iPad it runs as the iPhone app.

::tab[Android]
Ardia for Android is a signed APK from our GitHub releases, so you don't need the Play Store. Open [ardia.dev/downloads](https://ardia.dev/downloads) on your phone and download the APK.
:::

## Pair your iPhone with your Mac

Your iPhone joins the same end-to-end encrypted [sync](./sync.md) as your Macs. Turn on sync on your Mac first, using its default iCloud Drive folder.

:::steps
### Start on your iPhone [!toc]

In Ardia on your iPhone, open **Settings › Sync With Computer** and tap **Connect to Your Computer**.

### Show the code on your Mac [!toc]

On your Mac, go to **Settings › General › Sync**, click **Connect Another Device…**, then **Show Code**. On your iPhone, tap **Scan Code** and point the camera at it.

### Choose the sync folder [!toc]

Choose the **Ardia Sync** folder in iCloud Drive. Your Mac's tabs appear on your iPhone.
:::

:::note{notitle}
Can't scan? Type the 24 words of your recovery phrase instead. Your Mac shows them under **Connect Another Device**. Ardia uses the camera only to read the code your Mac shows.
:::

Once paired, you get:

- **Your Mac's tabs**, grouped by the spaces (profiles) on your Mac.
- **Pinned tabs and spaces** from your Mac.
- **Send tabs both ways**, from your iPhone to your Mac and back.
- **History and bookmarks**.

Your recovery phrase stays in your iPhone's Keychain.

To stop, open **Settings › Sync With Computer** and tap **Stop Syncing…**. Tabs on your iPhone stay, and your Mac stops seeing them. To sync again later, you'll need your Mac's code or your recovery phrase.

## Sync your Android phone

The Android app joins the same end-to-end encrypted [sync](./sync.md). It reads and writes a sync folder on your phone.

:::warning{notitle}
Ardia doesn't copy that folder between your devices. Another app has to do it, in both directions, for example Syncthing. iCloud Drive isn't available on Android, so use a folder that such an app can copy.
:::

We tested these steps with Ardia on Linux. Older versions of the app say "Mac" where these steps say "Computer".

:::steps
### Get the folder onto your phone [!toc]

Turn on [sync](./sync.md) on your computer. Then set up the app that copies your **Ardia Sync** folder to your phone, and wait until its files are there.

### Show the words on your computer [!toc]

Go to **Settings › General › Sync**, click **Connect Another Device…**, then **Show Words**.

### Enter them on your phone [!toc]

In Ardia on your phone, open **Settings › Sync With Computer** and tap **Connect to Your Computer**, then **Enter Recovery Phrase**. Type the 24 words and tap **Use Phrase**.

### Choose the folder [!toc]

Tap **Choose Folder…**, open the **Ardia Sync** folder on your phone, tap **Use this folder** and allow access.
:::

Once paired, you get:

- **Your computer's open tabs** on your phone, under **Spaces** on the start page, and your phone's open tabs on your computer.
- **Send tabs both ways.** On your phone, open the page menu and tap **Send to** with your computer's name.
- **Your computer's bookmarks** on your phone.
- **Your phone's history** on your computer.

Changes show up after the other app has copied the folder, so they can take a moment.

## Browse for Me

Ask a question and get one answer written from several web pages, with the sources cited.

- Type a search of three letters or more and tap the **Browse for Me** row under it. Voice search also has a **Browse for Me** button once it hears you.
- Ardia searches DuckDuckGo, reads the top five pages without your cookies or logins, and writes the answer on your phone: with Apple Intelligence on iPhone, or Gemini Nano on Android phones that support it.
- On a phone without an on-device model, Browse for Me needs your ChatGPT plan: the page asks you to **Continue with ChatGPT** instead of answering.
- Nothing from Browse for Me is saved to your history.

**Use your ChatGPT plan.** If you have ChatGPT Plus or Pro, you can choose **Continue with ChatGPT**. Your search and the text of the pages it read then go straight from your phone to OpenAI, and count toward your ChatGPT limits. To stop, disconnect ChatGPT in **Settings › Experimental › Browse for Me**.

### Talk to Me (iPhone)

Talk to Me reads Browse for Me's answers aloud. Turn it on in **Settings › Experimental › Browse for Me › Talk to Me**. It downloads a voice once, then speaks on your iPhone and sends nothing anywhere.

Nothing reads on its own: tap the speaker button at the end of an answer, or raise the phone to your ear. It's English only for now.

## Pinch to Summarize

Get a short summary of the page you're reading, in a card over the page.

:::steps
### Turn it on [!toc]

It's off until you turn it on. On iPhone, go to **Settings › Experimental** and turn on **Pinch to Summarize**. On Android, go to **Settings › Experimental › Pinch to Summarize**.

### Pinch the page [!toc]

On a page that's fully zoomed out, pinch in. Or open the page menu and choose **Summarize Page**.
:::

The summary is written on your phone: with Apple Intelligence on iPhone (an iPhone without it shows key lines from the page instead) and Gemini Nano on Android. On Android, you can instead pick your ChatGPT plan as the writer in **Settings › Experimental › Pinch to Summarize**. Then the text of each page you summarize, Incognito pages included, goes from your phone to OpenAI.

## Privacy on your phone

- Your tabs, history and settings stay on your phone, and in your sync folder if you pair with a Mac.
- The phone apps send us nothing unless you turn on **Share anonymous usage stats** in Settings, and then only counts and timings.
- Voice search uses your phone's own speech recognition, which may send what you say to Apple or Google.
- Gemini Nano runs on the phone, but Google's ML Kit, which Ardia uses to reach it, reports anonymous API usage to Google.

See [Privacy](./privacy.md) for the full picture.
