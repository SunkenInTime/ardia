keychain_paths() { sed -E 's/^[[:space:]]*"(.*)"[[:space:]]*$/\1/'; }

searched_keychains() {
  local listed
  listed="$(security list-keychains -d user)" || { echo "error: couldn't read the keychain search list" >&2; return 1; }
  printf '%s\n' "$listed" | keychain_paths | sed '/^$/d'
}

default_keychain() {
  local found
  found="$(security default-keychain -d user)" || { echo "error: couldn't read the default keychain" >&2; return 1; }
  printf '%s\n' "$found" | keychain_paths | sed '/^$/d' | awk 'NR == 1'
}

save_keychains() {
  local file="$1" default listed
  default="$(default_keychain)" || return 1
  listed="$(searched_keychains)" || return 1
  [ -n "$listed" ] || { echo "error: couldn't read the keychain search list (it came back empty)" >&2; return 1; }
  { printf '%s\n' "$default"; printf '%s\n' "$listed"; } > "$file"
}

prepend_keychain() {
  local keychain="$1" listed line
  listed="$(searched_keychains)" || return 1
  local -a list=("$keychain")
  while IFS= read -r line; do
    [ -n "$line" ] && [ "$line" != "$keychain" ] && list+=("$line")
  done <<<"$listed"
  security list-keychains -d user -s "${list[@]}" || return 1
  [ "$(searched_keychains | awk 'NR == 1')" = "$keychain" ] \
    || { echo "error: $keychain isn't first in the keychain search list" >&2; return 1; }
}

isolate_keychain() {
  local keychain="$1" searched
  security list-keychains -d user -s "$keychain" || return 1
  security default-keychain -d user -s "$keychain" || return 1
  searched="$(searched_keychains)" || return 1
  [ "$searched" = "$keychain" ] || { echo "error: the search list isn't the test keychain alone: $searched" >&2; return 1; }
}

restore_keychains() {
  local file="$1" default saved now wanted line
  local -a list=()
  [ -s "$file" ] || { echo "error: no saved keychain settings at $file, so nothing was restored" >&2; return 1; }
  saved="$(cat "$file")" || return 1
  default="$(printf '%s\n' "$saved" | awk 'NR == 1')"
  while IFS= read -r line; do
    [ -n "$line" ] && list+=("$line")
  done <<<"$(printf '%s\n' "$saved" | tail -n +2)"
  if [ ${#list[@]} -gt 0 ]; then security list-keychains -d user -s "${list[@]}" || return 1; fi
  [ -z "$default" ] || security default-keychain -d user -s "$default" || return 1
  now="$(searched_keychains)" || return 1
  wanted="$(printf '%s\n' "${list[@]}")"
  [ "$now" = "$wanted" ] || { echo "error: the keychain search list wasn't restored: $now" >&2; return 1; }
  [ -z "$default" ] || [ "$(default_keychain)" = "$default" ] \
    || { echo "error: the default keychain wasn't restored" >&2; return 1; }
}

team_identity() {
  local keychain="$1" kind="$2" team="$3" hash subject certificates
  certificates="$(security find-certificate -a -Z -p "$keychain")" || return 1
  while read -r hash; do
    [ -n "$hash" ] || continue
    subject="$(printf '%s\n' "$certificates" | awk -v wanted="$hash" '
      /^SHA-1 hash:/ { taking = ($3 == wanted && !found); next }
      taking { print }
      taking && /END CERTIFICATE/ { taking = 0; found = 1 }' | openssl x509 -noout -subject -nameopt RFC2253 2>/dev/null)" || continue
    subject="$(printf '%s' "$subject" | sed 's/^subject= *//')"
    case ",$subject," in *",OU=$team,"*) printf '%s\n' "$hash"; return 0 ;; esac
  done <<<"$(security find-identity -v -p codesigning "$keychain" | sed -n "s/^ *[0-9][0-9]*) \([0-9A-F]\{40\}\) \"$kind: .*\"\$/\1/p")"
  return 1
}
