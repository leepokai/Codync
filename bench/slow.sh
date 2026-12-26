dev=/dev/$(lsblk -no PKNAME "$(findmnt -no SOURCE /)"); echo "$dev"
for c in "100M 2G 100%" "40M 1G 50%"; do set -- $c; echo "== disk $1/s, memory $2, cpu $3"
sudo --preserve-env=EXE systemd-run --scope -q -p "IOReadBandwidthMax=$dev $1" -p "IOWriteBandwidthMax=$dev $1" -p MemoryMax=$2 -p CPUQuota=$3 bash bench/all.sh 21902 s717 s2000; done
