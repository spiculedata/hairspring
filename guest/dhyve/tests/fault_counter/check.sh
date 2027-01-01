up() { read u _ < /proc/uptime; echo ${u%.*}${u#*.}; }
end=$(($(up) + 700)); last=-1; asked=0
while [ $(up) -lt $end ]; do
  v=$(nc -w 1 db 5000 < /dev/null 2>/dev/null)
  if [ -n "$v" ]; then
    asked=$((asked + 1))
    if [ "$v" -le $last ]; then echo "db gave $v after $last"; exit 1; fi
    last=$v
  fi
  sleep 0.1
done
echo "$asked answers, the last was $last"
