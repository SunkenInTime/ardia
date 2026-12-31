# sync

Syncs a profile's pins, open tabs, settings and more through a folder that every computer of a person can see. The records and
the merge rules are in [`sync-merge`](../sync-merge/README.md).

## A quit that leaves a stuck folder

Each access to the sync folder runs on a thread of its own, so a quit can stop waiting for it (#16366). An access that was left
behind asks before every change (`vault/access.rs`), so it can't begin another one. Only a change that was already under way can
still land. The next start finds out whether it did, as for a write whose answer never came.

## A pin that arrives under an old key

A pin's record is named by its key. A tab whose pin has no key of its own uses its tab id. When a computer joins, its pins take
the keys of the matching pins and keep their tab ids. A computer that joins later can still know such a pin by its old key, and
that is now the id of a tab with another key.

`adapters/pinned/ids.rs` decides whether the record means the pin or folder in that tab (#17529). It does if

- that pin or folder was removed in sync, or
- it has the same address, or for a folder the same name or a page in common.

Otherwise both are kept. `old_key_tests.rs` has the cases with three computers.

### A page never undoes somebody's change

A pin's page, folder, place, name and icon are one record, and the later one wins as a whole. So a page that somebody goes on to
could undo a move that had already arrived in the folder (#19109, #19113). Each sync looks for changes twice, before and after
it reads the others' files (`ExtractContext::has_pulled`). A new page is decided the second time, and it waits one sync if the
others have a new folder, place, name or icon. For loose pins and Top Apps, a change to `u` also makes the page wait because
`u` holds the pin's own address (#19335). In a folder, `u` holds the current page, so another visit can go out in the same sync.

If the others removed the pin, it stays removed, and the page stays open as an ordinary tab. A tab in another window stays
open as well if somebody has opened it there and it's on another page than the pin's own address. A pin removed on this
computer closes such a tab as before. A sleeping pin keeps its page while it waits. Nothing is remembered for this, so a
restart doesn't matter. Sync sends a locally edited address for a loose pin or Top App immediately. It does the same for
the page of a pin without an open window, because applying the other record would replace the saved one. If the other
change is still on its way, the later one wins. If the sync folder can't be read, the page waits until it can.

A cycle skips pins and open tabs if nothing they read has changed (`adapters/pinned/settled.rs`), but never while a page waits for the pull (#19436).

### A sleeping pin keeps its page

A sleeping pin that shows another page than its own address stays on it when a pin changes elsewhere (#19116). It only takes the
page of its record if that is new (`brings_a_page`): the pin was removed or never here, a loose pin or Top App got another own
address, or somebody went on in a pin in a folder. A sleeping pin on its own address always follows its record.

A pin that is moved into or out of a folder elsewhere takes the page of its record too. In a folder, the page is part of the
record. If a pin kept its older page there, that would go out at the next sync, or after a restart, and replace the newer one.

What stays:

- If the later computer gave a pin another address before it joined, both pins are kept. Nothing tells whether it still means the
  same page.
- A computer with 0.2.53 doesn't have this rule. If the old key reaches it, it can still replace the other pin and sync that.

## Folders hidden past 32 levels

`adapters/pinned/folds.rs` notes which synced folders a computer hides in a shallower one, so they aren't published as deleted.
The note is kept in two places on purpose (#18977). The session holds the one that counts, saved with the folders it describes,
so a quit can't split them. The sync state holds a copy for earlier builds. A folder shown again is `null` in the session
note while that copy still lists it, so the copy can't hide it again. Folders only an earlier build noted still count.

## A pin moved before a computer joins again

A computer that joins applies the shared records before it sends its own. `with_unsent_moves` and `shared_rows` in
`adapters/pinned/claims.rs` keep what a person did there in the meantime (#18457): a move that isn't sent yet wins over every
shared change that is older, also over a removed pin and an ungrouped folder. A newer shared change wins over the move. If the
folder itself was moved elsewhere, the pin goes along.

That also counts for a page that was never synced and was put into a folder there (#18528). A page opened directly in a folder
has no noted time, so it doesn't bring an ungrouped folder back.

What stays: Ardia notes a time only for moving a pin. A removal, a new name, a new address or a moved folder that wasn't sent
before is undone when the computer joins again (#18459).

## A removed pin that comes back

After a pin is removed elsewhere, its tab can stay open as an ordinary tab, and a person may go on in it. If the pin comes back,
it only takes a tab that still shows its page by `same_address` (#18537). Any other tab gets a key of its own, and the pin gets
a new tab.

With "All Open Tabs" synced, all computers share the left-over tab (#18575). So its new key is made of the old key and the
address, the same on each of them (`adapters/pinned/shared_key.rs`). The rule only covers tabs left over from a removed pin, known
by the pin's empty record (`removed_pins.rs`). A sleeping one nobody used is taken by the pin, so the page it showed isn't kept.
Which page the removed pin had is only known until Ardia restarts. After that such a tab stays beside the pin if the pin comes
back with another page.

A computer that already had the page as its own pin before it joined knows the tab by its own key. So it notes in memory which
pin such a tab was (#18569). When the pin comes back, the tab gets that pin's key, unless it has been pinned again by hand or
another tab already has the key. The page is still there twice, once as the pin and once as the ordinary tab, after a restart in
between, with "All Open Tabs" synced (#18763), and with "Share tabs across windows" and more than one window (#18775).

After each sync, all windows take over the pins of the first window whose pins changed, looking at the focused one first. A pin
that's only placed in another window is dropped if something else changed in front, and the next sync removes it everywhere
(#18925). So if a returning pin's tab is only open in another window than the profile's first one, the pin gets a new tab there,
and all windows get a sleeping copy as usual. Only then does the open tab take the place of its window's copy
(`open_copies.rs`). It takes over everything the windows compare, so it never counts as a change of its own. These are two
writes. If the tab goes to another page in between, it's left alone (#19037). If the second write fails, it stays an ordinary tab
beside the pin, and no page is lost.

A returning pin takes no tab in a split view, in any window. The split remembers what the tab was when the split was made. Ending
it would make the tab an ordinary one again, and the pin would be gone. The pin gets a new tab, and the open one stays beside it.

A pin in a folder has two records: the page it shows (`pin:t:`) and its own address (`pgh:`). A removal deletes both. If the pin
comes back from a computer that was offline, that computer sends the address again in the same sync, although it hasn't changed.
Otherwise the others would use the page the pin shows as its address and send that to everybody (#18558).

An open tab that becomes the pin again shows the pin's own address, while the record can have another page. That isn't a page
somebody went on to, so it's noted as known and isn't sent (`forget_pages_sync_wrote`). The note is only in memory. After a
restart the page can go out once.

What stays:

- A tab at the pin's page after a redirect, with a `#part`, or with `www.` or `http` is there beside the pin.
- If a person goes on in a left-over shared tab and pins it, the old page can stay as an extra tab: if another computer has the
  tab awake, after a restart, or if sync was turned off and on just before.
- If an earlier left-over tab was cleaned up on only one computer, a shared tab can become two (#18731).

## Deleted Spaces

Deleting a profile on a computer keeps its `prof:` record, so other computers can still add it. Phones can't delete a
Space themselves, so a computer tells them (#13529, #14689). A phone then permanently deletes the history it kept for that
Space, moves the Space's open tabs to Archive and stops listing the Space. Tabs already in Archive stay, and so do cookies
and logins, which all Spaces share on a phone. The synced files stay in the folder, and the phone's encrypted copy of them
stays too, so a Space that comes back has its synced history again.

A computer's `dev:<device id>` record in the `app` scope also has `c`, its computer id. The `spaces:<computer id>` record in the
`spaces` scope is `{ h: [sync ids], g: { <sync id>: ms }, o: [computer ids] }`: the Spaces that computer has, the ones it deleted
with their data, and the other computers it knows.

- **What a computer says.** Each computer keeps one `spaces:` record under a random id that survives turning sync off and on
  (`crates/sync/src/adapters/spaces.rs`). `h` lists every Space it has a copy of, including ones with sync turned
  off, ones missing from an older session, and ones it was paired with in an earlier setup. A Space moves from `h` to `g`
  only after the deletion is saved and the browsing data is deleted. If some of it can only go at a restart, Ardia checks
  again at the next launch and says so then. When the data stays on the computer (it is shared, or
  in Chromium's `Default` folder), the Space stays in `h`. While a computer is joining, `h` is left out.
- **What the person is told.** The delete question on a computer says that the history goes from synced phones too, for a
  profile that was ever synced and whose data is deleted with it, also while sync is off: joining the same setup again
  tells phones then (`crates/ui/src/settings/delete_profile.rs`).
- **Only in its own setup.** A computer remembers which sync setup each Space was synced in, and tells its deletion only there.
  Another setup, made with a new recovery phrase or joined later, may not know every computer that still has the Space.
  Going back to the first setup tells it again.
- **Nobody else changes it.** Leaving sync, Remove Device and compaction don't touch the record, so a computer that is gone
  still counts. A computer that finds its own record changed by something it didn't write (it was restored from a backup,
  or a copy of it is running) takes a new id and leaves the old record as it is, except
  that it fills in a `hold-` record it wrote itself with the Spaces it had when it took the new id. A Space it gets later
  isn't added, because the other copy can only have that one by syncing, and then it says so itself. The computer then
  counts twice, and phones keep every Space in either.
- **Devices.** Computers also write a record under each device id they see in `dev:`. It says the device is accounted for (a
  phone, or a computer with its own record), or it is empty for a computer on an older version, which counts as "may have
  it" until that computer updates. A device that left before any computer wrote one could have been either, so phones wait
  while its `dev:` tombstone exists.
- **A copied data folder** (a new computer set up from an old one) would share the old computer's identity. The ledger
  remembers the machine it was made on, kept only on that computer. On another machine it takes a new id, and sync asks for
  the recovery phrase and joins as a new device, as it already did wherever the key isn't copied.
- **Their own scope.** The records live in a scope named `spaces`. A computer numbers its files there under an id made for
  each launch, not its device id, and reads the scope again from the start. Two computers with the same history (copied
  before this version, or restored from a backup) would otherwise use the same number twice, and other devices read only
  one of two files with the same number. A launch that changes nothing writes nothing. A phone reads the scope once some
  `dev:` record has a `c`.
- **While a file is downloading or unreadable**, a computer can't tell what it said last, so it leaves its record alone. If
  what it has differs from that record, or that record isn't the last one it wrote, it lists what it has under a separate
  `hold-` id. It empties that list once every file is read and the record
  it wrote last, or a newer one, is there.
- **When a phone acts** (`crates/mobile-sync/src/companion/spaces.rs`). Some `g` names the Space, no `h` does, every
  record has its `h`, every device in `dev:` and `o` is accounted for, no file is downloading, unreadable, refused for its
  clock or missing from a sequence, and another Space is left. Anything else keeps everything. If every Space was deleted,
  the phone keeps the last one it lists.
- **Only what is marked with the Space goes.** Tabs and visits without a Space stay on the phone and follow whichever Space is
  the default, even when the default one is deleted.
- **Never a deletion.** A `prof:` record that disappears, Remove from Sync, turning sync off for a profile or a computer,
  deleting the sync data, and a new recovery phrase.
- **Once.** The phone's database keeps a receipt for each Space it cleared, written in the same transaction as the clear,
  after the writes already queued (`crates/mobile-store/src/store_spaces.rs`). A restart, another sync folder, turning
  sync off and on or a failed sync save can't lose it. It has the deletion time each computer gave, the newest stamp seen
  of each `spaces:` record, and whether the Space came back since. Sync works out the rest again each time. "Certain"
  means every condition under "When a phone acts" holds and no record is missing or older than its stamp in the receipt:

  | Receipt | Now | The Space is | Its tabs and visits | Clear |
  | --- | --- | --- | --- | --- |
  | none, or it came back | a computer has it | listed | synced as usual | no |
  | none | deleted, not certain | listed | synced as usual | no |
  | none | deleted, certain | hidden | kept out of sync | yes, and again until it succeeds |
  | cleared | an older record has it | hidden | kept out of sync | no |
  | cleared | no new deletion, or not certain | hidden | kept out of sync | no |
  | came back | no new deletion, or not certain | listed | synced as usual | no |
  | cleared or came back | new deletion, certain | hidden | kept out of sync | yes |
  | unreadable | a computer has it | listed | synced as usual | no |
  | unreadable | anything else | hidden | kept out of sync | no |

  A hidden Space's tabs and visits always stay out of sync, a tab restored from Archive too, because those of an unknown Space
  go to the default one. Moving the tab to another Space syncs it again.

  The Space came back when a computer has it in a record the receipt doesn't know, or in a newer one. When that record was
  written doesn't matter: it can be older than the clear and arrive after it. A deletion is new when a computer in the receipt
  gives a later time or, after the Space came back, when any other computer gives a time later than all of those. Otherwise it
  is the same deletion, as when a computer that got a new id repeats its old times.
- **Known limits.** A computer that added the Space while offline isn't known until it syncs. Two kinds of computer on an
  older version can't be seen at all: one that turned sync off before any computer had this version, and longer ago than
  its `dev:` tombstone lasts (45 to 90 days), and one that shares another's device id (above), until it updates. Two
  running copies that also have the same machine id (a cloned virtual machine) look like one until both have changed the
  record. A computer that never comes back, was erased without turning sync off, never updated, was restored from a
  backup made before its Spaces changed, or left sync before it updated keeps its Spaces on the phones for good. Visits
  made without a Space while the deleted one was the default show in the next default Space. That is on purpose: which
  Space they belonged to is a guess, because the default can change as files arrive, and a wrong guess would delete history
  for good (#14677).
- **When a phone clears too much.** A phone can't know of a computer that has the Space but hasn't told it: one that got the
  Space while offline, one whose newest file hasn't arrived, or one of the two older kinds above. If the others deleted the
  Space, the phone deletes its history for good, although that computer still has it. Only what the phone gets back through
  sync returns. If the clear was already done, the record that arrives late brings the Space back, and nothing more is deleted.
- **When a phone keeps too much.** After a clear, a Space that came back and was deleted again before the phone synced stays
  hidden with what the phone still has, unless a computer already in the receipt deleted it. The same goes for a return whose
  receipt couldn't be saved before the deletion arrived. A different computer whose clock is behind the earlier deletions leaves
  the Space listed. If sync starts over in a folder that misses a record from the receipt, the phone never clears that Space
  again.

## A pin that opens a local file

A pin whose saved address starts with `file:` stays on its own computer (#16578). Sync leaves its page (`pin:t:`), nested
position (`pinn:t:`) and home (`pgh:`) out of new changes. Earlier records stay in place because deleting them would take the
pin away on other computers. A web pin showing a file still sends its web address and leaves out the file's page title.
When a computer joins, a file pin showing a web page stays separate from a shared pin for that same page.

A group with only local files stays local too. Otherwise a second computer could see an empty group and remove it on the
next sync. A local file follows its shared group when someone moves that group elsewhere. If they remove the group, the
file stays in its original outer group if that still exists. Otherwise it stays pinned on its own.

## One visit from another device

After one page arrives, the next look at history reads only that page if nothing else in history changed (`try_incremental` in
`adapters/history/extract.rs`). Otherwise it reads all of it: after a second change or a removal, on a new day, at the limit of
100,000 pages, when a page moves to another address, and while sync joins, rebases, recovers or retries an apply.

`HistoryExtractAnchor::source` is never read on purpose: the weak reference keeps the last list's address taken, because
`source_of` recognises a list by its address (#18483, #19317). It can go once `source_of` stops using addresses.

## A page visited at two addresses

The history lists `docs`, `docs/` and `docs#part` as one entry, but each address has a record of its own in sync (#18490).
`adapters/history.rs` and `adapters/history/extract.rs` keep them from deleting each other:

- When an entry moves to another address, sync sends the new address and the deletion of the old one together. That deletion's
  stamp is right after the version it replaces (`Extraction::replacing`), so any newer visit to the old address wins. A page that
  a person deleted keeps the time of the sync, and so does an address whose version is older than 15 days. Otherwise its deletion
  would be cleaned up too soon.
- While two addresses of an entry are live, neither is deleted. A leftover record goes away with the page or when it gets too old.
- An address that was deleted doesn't remove the entry while another one is live. The browser engine keeps its visits, too: when
  the engine reports a deleted address, the app drops the whole entry. Once the last address goes, the engine deletes all of them.
  That includes the one with or without the last slash, for which there may be no record any more.
- Different entries can share a Chromium address (#19320). For example, a phone can send `https://a.example?x=1` and
  Chromium stores `https://a.example/?x=1`. Before deleting engine rows, sync, the history window and the CLI keep
  addresses used by a surviving entry, including one arriving in the same sync. Otherwise Chromium's deletion report
  would remove that entry and send another deletion on the next sync.
- All addresses of a page go to the engine in one delete call, even if that makes the call longer than usual. When a call fails,
  the next sync only asks for pages that are still in history (#18739). For the same reason, Recently Closed and typed redirects are cleaned after the
  calls even if one failed.
- A moved address leaves Recently Closed and typed redirects alone. A deleted one is forgotten in both (#18703). It was a move if the live address came from the
  same device and still has a visit of the old one.
- Of two live addresses, the one with the older last visit is listed. Versions before this rule do the same, so an old and a new
  version agree.

`same_page_tests.rs` tries every order of up to five visits, deletions and syncs on two devices, also with one on the old version
(`before_18490.rs`), and compares them with two old ones. It checks the history list, not the engine's own rows. `SAME_PAGE_STEPS=6` takes half a minute.

With six steps and a deletion, a device running the old version can still lose a visit or bring one back.

## Two visits followed by a deletion

When two computers visit the same address before either syncs, one can have both visits while the shared record still has
only one of them. Sending the combined list later must leave a subsequent deletion in place (#18476). When a computer
accepts a record, it remembers the visits it has at that moment. As long as the list holds nothing newer, sync puts it one
clock tick after that record. A visit made afterwards isn't in what it remembered, so the list gets the usual fresh stamp
and wins over a deletion with an earlier one. If the deleting computer's clock is ahead, its deletion can still carry the later
stamp and win over a visit it never saw. After a restart nothing is remembered, and the list also gets a fresh stamp, so a
deleted page can come back.
A record stamped at the time of its last visit can be a first upload at a new address. Its other visits may still be unknown to
the computer that deleted the page, so they keep the usual fresh stamp too.
This also works after more than 15 days offline. The age limit on moved addresses protects deletion records from early
cleanup and doesn't apply to live lists.

## Passwords that arrive from another device

Sync needs a complete list before it adds, changes or removes a password. Otherwise it could mistake a login it can't
read for one that's already gone. On Windows, Chromium enables `kSkipUndecryptablePasswords` by default, but
`chromium-win-strict-login-list.patch` makes `GetAllLogins` fail if even one login can't be decrypted. Sync can keep
the Windows default and stop the write on a read error (#15417). On macOS and Linux, `PasswordReadsCanBePartial`
blocks both Sync reads and writes when that feature is enabled.

## Flushing records on a Samba share

Samba requires a writable file handle for a flush. On macOS, a volume that refuses a full flush gets a plain `fsync`
for files but not for folders, so the store still counts that folder flush as weak and keeps older copies (#18836).
The store opens a temporary file for writing to flush it, and reopens it read-only only when the file has no write
access, as under a umask of `0222` (#18836).
