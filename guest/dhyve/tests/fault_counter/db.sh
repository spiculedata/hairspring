# Each question gets the next number. The bug: a number is given away before it is saved, and only every 20th is saved.
# With SAVE=all the next number is saved before this one is given away, in one step, so that no restart can bring a number back.
n=$(cat /data/n 2>/dev/null || echo 0)
while :; do
  if [ "$SAVE" = all ]; then echo $((n + 1)) > /data/new && mv /data/new /data/n; fi
  echo $n | nc -l -p 5000 > /dev/null
  n=$((n + 1))
  if [ "$SAVE" != all ] && [ $((n % 20)) = 0 ]; then echo $n > /data/n; fi
done
