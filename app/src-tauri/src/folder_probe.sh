# The only caller supplies a fixed folder. Never print names or inspect existing files.
exec 2>/dev/null
if ! /bin/ls -Af "$dir" >/dev/null; then
    printf 'list-failed\n'
    exit 0
fi
cd "$dir" || { echo list-failed; exit 0; }
file=$(/usr/bin/mktemp .shifu-check.XXXXXXXX) || { echo create-failed; exit 0; }
trap '/bin/rm -f "./$file"' EXIT
if ! printf 'shifu' > "./$file"; then
    result=create-failed
elif [ "$(/bin/cat "./$file")" = shifu ]; then
    result=ok
else
    result=read-failed
fi
if /bin/rm "./$file"; then
    trap - EXIT
    echo "$result"
else
    echo cleanup-failed
fi
