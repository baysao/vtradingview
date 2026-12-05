# Run a native Windows program that git-bash cannot exec (the msys-linked redis-windows build
# exits 127 under bash), passing every argument, stdin and the exit code through.
#   powershell -NoProfile -File scripts/native.ps1 <exe> [args...]
$exe = $args[0]
$rest = @($args | Select-Object -Skip 1)
& $exe @rest
exit $LASTEXITCODE
