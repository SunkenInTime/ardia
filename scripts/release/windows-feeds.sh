windows_feeds_here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
windows_update_key="${windows_update_key:-$windows_feeds_here/../build/windows/windows-update.pem}"

windows_feed_field() {
  local facts
  facts="$(node "$windows_feeds_here/windows-feed-check.mjs" "$1" --key "$windows_update_key" ${3:+--channel "$3"})" || return 1
  case "$2" in
    version) echo "${facts% *}" ;;
    build) echo "${facts##* }" ;;
    *) return 1 ;;
  esac
}

windows_feed_channel() {
  case "$1" in
    windows-update-stable.feed) echo stable ;;
    *) echo nightly ;;
  esac
}

windows_live_build() {
  [ -f "$live_windows/$1" ] || { echo 0; return; }
  windows_feed_field "$live_windows/$1" build "$(windows_feed_channel "$1")" \
    || die "$stable_tag's $1 isn't a Windows update envelope the release key signed with a manifest installed apps accept"
}

windows_build_too_low() {
  die "$stable_tag's $1 is at build $live_build and $version is build $windows_feed_build, so installed Windows apps would never update to it: raise ARDIA_BUILD in version.env above $live_build and build again (nothing was uploaded)"
}

windows_check_later() {
  windows_check_tags+=("$1")
  windows_check_files+=("$2")
  windows_check_sources+=("$3")
}

plan_windows_feeds() {
  windows_nightly_feed=()
  windows_check_tags=()
  windows_check_files=()
  windows_check_sources=()
  live_windows="$work/live-windows"
  mkdir -p "$live_windows"
  local live_assets name live_build
  if [ "${live_feed_listed_tag:-}" = "$stable_tag" ]; then
    live_assets="$live_feed_listed_names"
  else
    live_assets="$(gh release view "$stable_tag" -R "$REPO" --json assets -q '.assets[].name')" \
      || die "couldn't list $stable_tag's assets, so the live Windows feeds can't be compared"
    live_feed_listed_tag="$stable_tag"
    live_feed_listed_names="$live_assets"
  fi
  for name in windows-update-stable.feed windows-update-nightly.feed; do
    grep -qx "$name" <<<"$live_assets" || continue
    gh release download "$stable_tag" -R "$REPO" -p "$name" -D "$live_windows" --clobber \
      || die "$stable_tag lists $name but it wouldn't download: replacing it blind could move installed Windows apps to an older build"
    windows_live_build "$name" >/dev/null
  done
  if [ "$channel" = stable ]; then
    for name in windows-update-stable.feed windows-update-nightly.feed; do
      live_build="$(windows_live_build "$name")"
      if [ -n "$windows_feed_build" ] && [ "$name" = windows-update-stable.feed ] && [ "$live_build" -ge "$windows_feed_build" ]; then
        windows_build_too_low "$name"
      fi
      if [ -n "$windows_feed_build" ] && { [ "$name" = windows-update-stable.feed ] || [ "$live_build" -le "$windows_feed_build" ]; }; then
        cp "$windows/windows-update.feed" "$work/$name"
        windows_check_later "v$version" "$work/$name" "$windows/windows-update.feed"
      elif [ "$live_build" -gt 0 ]; then
        cp "$live_windows/$name" "$work/$name"
        windows_check_later "v$version" "$work/$name" "$stable_tag"
        echo "note: the live $name (build $live_build) carries over to $version"
      else
        continue
      fi
      assets+=("$work/$name")
      echo "PASS  $name joins the release"
    done
  elif [ -n "$windows_feed_build" ]; then
    live_build="$(windows_live_build windows-update-nightly.feed)"
    if [ "$live_build" -ge "$windows_feed_build" ]; then
      [ "$live_build" = "$windows_feed_build" ] \
        && [ "$(windows_feed_field "$live_windows/windows-update-nightly.feed" version nightly)" = "$version" ] \
        || windows_build_too_low windows-update-nightly.feed
      echo "note: the live Windows nightly feed already offers $version (build $live_build), so it stays"
    else
      cp "$windows/windows-update.feed" "$work/windows-update-nightly.feed"
      windows_nightly_feed=("$work/windows-update-nightly.feed")
      windows_check_later "$stable_tag" "$work/windows-update-nightly.feed" "$windows/windows-update.feed"
    fi
  fi
}

windows_feed_restore_command() {
  local tag="$1" name="$2" source="$3" kept
  kept="${TMPDIR:-/tmp}"
  kept="${kept%/}/$name"
  if [ -f "$source" ]; then
    printf 'cp %q %q && gh release upload %q -R %q --clobber %q' "$source" "$kept" "$tag" "$REPO" "$kept"
  else
    printf 'gh release download %q -R %q -p %q -O %q --clobber && gh release upload %q -R %q --clobber %q' \
      "$source" "$REPO" "$name" "$kept" "$tag" "$REPO" "$kept"
  fi
}

check_windows_feeds() {
  windows_feeds_live=1
  local live_feed="$work/live-feed" index tag file name
  for index in ${windows_check_tags[@]+"${!windows_check_tags[@]}"}; do
    tag="${windows_check_tags[$index]}"
    file="${windows_check_files[$index]}"
    name="$(basename "$file")"
    mkdir -p "$live_feed"
    if gh release download "$tag" -R "$REPO" -p "$name" -D "$live_feed" --clobber \
      && cmp -s "$file" "$live_feed/$name"; then
      echo "PASS  $tag serves the $name just published"
    else
      echo "FAIL  $tag serves the $name just published (put it back: $(windows_feed_restore_command "$tag" "$name" "${windows_check_sources[$index]}"))"
      windows_feeds_live=0
    fi
  done
}

restore_windows_feeds() {
  local feed="$1" release_channel="$2" new_build live_assets name live_build upload
  local names=(windows-update-nightly.feed) uploads=()
  [ "$release_channel" = nightly ] || names=(windows-update-stable.feed windows-update-nightly.feed)
  new_build="$(windows_feed_field "$feed" build "$release_channel")" \
    || die "$feed isn't a Windows update envelope the key in $windows_update_key signed with a manifest installed $release_channel apps accept"
  windows_check_tags=()
  windows_check_files=()
  windows_check_sources=()
  live_windows="$work/live-windows"
  mkdir -p "$live_windows"
  live_assets="$(gh release view "$stable_tag" -R "$REPO" --json assets -q '.assets[].name')" \
    || die "couldn't list $stable_tag's assets, so the live Windows feeds can't be compared"
  for name in windows-update-stable.feed windows-update-nightly.feed; do
    grep -qx "$name" <<<"$live_assets" || continue
    gh release download "$stable_tag" -R "$REPO" -p "$name" -D "$live_windows" --clobber \
      || die "$stable_tag lists $name but it wouldn't download: replacing it blind could move installed Windows apps to an older build"
    windows_live_build "$name" >/dev/null
  done
  for name in "${names[@]}"; do
    live_build="$(windows_live_build "$name")"
    if [ "$live_build" -ge "$new_build" ]; then
      echo "note: the live $name (build $live_build) is at or past build $new_build, so it stays"
      continue
    fi
    cp "$feed" "$work/$name"
    uploads+=("$work/$name")
    windows_check_later "$stable_tag" "$work/$name" "$feed"
    echo "PASS  $name moves from build $live_build to $new_build"
  done
  windows_uploads_failed=0
  for upload in ${uploads[@]+"${uploads[@]}"}; do
    gh release upload "$stable_tag" -R "$REPO" --clobber "$upload" || {
      echo "note: gh release upload exited with an error for $(basename "$upload"); reading it back to see what $stable_tag serves"
      windows_uploads_failed=1
    }
  done
  check_windows_feeds
}
