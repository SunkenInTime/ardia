# shellcheck shell=bash
without_root() {
  ROOT="$1/" LC_ALL=C awk 'index($0, ENVIRON["ROOT"]) == 1 { $0 = substr($0, length(ENVIRON["ROOT"]) + 1) } { print }'
}

manifest_editions() {
  awk '
    /^[ \t]*\[/ {
      crate = /^[ \t]*\[[ \t]*package[ \t]*\]/
      workspace = /^[ \t]*\[[ \t]*workspace[ \t]*\.[ \t]*package[ \t]*\]/
      if (crate) own = "2015"
    }
    (crate || workspace) && /^[ \t]*["\047]?edition["\047]?[ \t]*[.=]/ {
      value = "inherited"
      if (match($0, /^[^.=]*=[ \t]*["\047][0-9]+["\047]/)) {
        value = substr($0, RSTART, RLENGTH)
        gsub(/[^0-9]/, "", value)
      }
      if (crate) own = value; else shared = value
    }
    END { print (own ? own : "none"), (shared ? shared : "none") }
  '
}

crate_edition() {
  local folder="./$1" own shared inherits=
  while [ "$folder" != . ]; do
    folder="${folder%/*}"
    if [ -f "$folder/Cargo.toml" ]; then
      read -r own shared < <(manifest_editions <"$folder/Cargo.toml")
      if [ -z "$inherits" ]; then
        case "$own" in
          none) ;;
          inherited) inherits=1 ;;
          *) echo "$own"; return 0 ;;
        esac
      fi
      if [ "$shared" != none ]; then echo "$shared"; return 0; fi
    fi
  done
  echo 2015
}

check_files() {
  local edition="$1" root scratch file status=0
  root="$(pwd -P)"
  scratch="$(mktemp -d "${TMPDIR:-/tmp}/rust-files.XXXXXX")"
  while IFS= read -r -d '' file; do
    if [ -f "$file" ]; then
      cat <"$file" >"$scratch/source"
    elif [[ "$(git --literal-pathspecs ls-files -t -- "$file")" == "S "* ]]; then
      git cat-file blob ":./$file" >"$scratch/source"
    else
      continue
    fi
    rustfmt --edition "${edition:-$(crate_edition "$file")}" --check <"$scratch/source" >"$scratch/diff" 2>&1 || echo "rustfmt failed on $file" >>"$scratch/diff"
    [ -s "$scratch/diff" ] || continue
    SHOWN="$root/$file" awk '{ at = index($0, "<stdin>"); if (at) $0 = substr($0, 1, at - 1) ENVIRON["SHOWN"] substr($0, at + 7); print }' "$scratch/diff"
    printf '%s\0' "$file" >>"${failed_files:-/dev/null}"
    status=1
  done
  rm -rf "$scratch"
  return $status
}

check_format() {
  local edition="$1" root scratch status=0
  shift
  root="$(pwd -P)"
  scratch="$(mktemp -d "${TMPDIR:-/tmp}/rust-fmt.XXXXXX")"
  cargo fmt --check -- --verbose >"$scratch/log" 2>&1 || status=1
  grep -Ev '^(Formatting|Spent|Using rustfmt config file) ' "$scratch/log" || true
  sed -n 's/^Formatting //p' "$scratch/log" | without_root "$root" | sed -e :up -e 's|[^/][^/]*/\.\./||' -e 't up' >"$scratch/reached"
  git ls-files -z --cached --others --exclude-standard -- "$@" | REACHED="$scratch/reached" perl -0e '
    { local $/ = "\n"; open my $in, "<", $ENV{REACHED} or die "$!\n"; while (<$in>) { chomp; $seen{$_} = 1 } }
    chomp(my @files = <STDIN>);
    /^([^\n]+)\n/ and delete $seen{$1} for @files;
    $seen{$_}++ or print "$_\0" for @files;
  ' >"$scratch/unreached" || status=1
  check_files "$edition" <"$scratch/unreached" || status=1
  rm -rf "$scratch"
  return $status
}
