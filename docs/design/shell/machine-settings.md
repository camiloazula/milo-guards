# Machine settings on macOS and Linux

Part of [the shell guard's design](../shell.md).

Contents:

- [Security switches and boot settings](#security-switches-and-boot-settings)
- [The firewall](#the-firewall)
- [Services the system runs](#services-the-system-runs)
- [Stopping a service](#stopping-a-service)
- [Other service managers](#other-service-managers)
- [Backups and machine-wide preferences](#backups-and-machine-wide-preferences)

`system_settings` also covers the changes to the machine that `sudo` does not
show. The guard keeps to what is system-wide or turns protection off; reading
a setting and a user's own settings stay safe, with two exceptions that
change what every later program of the user starts with: `launchctl config
user` and `launchctl setenv` (and `unsetenv`). Callers treat the rule as one
of their strictest, so each family below was added on that test.

## Security switches and boot settings

- **Security switches.** `spctl --master-disable`, `--global-disable` and
  `--disable` (Gatekeeper), `spctl --add` (a rule that lets what it names
  pass Gatekeeper's check), `spctl kext-consent disable` and `add` (kernel
  extensions load without the user's consent) and `spctl developer-mode
  enable-terminal` (the terminal's programs skip Gatekeeper); `csrutil
  disable`, `authenticated-root disable` and `enable --without …` (System
  Integrity Protection); `setenforce` to anything but `1` or `Enforcing`;
  any write to `/etc/selinux/config` ### Environment variables of later sessions

A variable the user's later sessions start with is a setting of the machine
in all but name: `PATH` or `DYLD_INSERT_LIBRARIES` changes what every program
they run next is. `setx` writes one to the user's registry,
`HKCU\Environment`, as `reg add HKCU\Environment` does, so any `setx` with an
operand or an option but its help is `system_settings`, for every name
(`setx PATH C:\evil`, `setx FOO bar`, `setx /F x.txt`, `setx /K HKCU\x
PATH`), in cmd, PowerShell and a POSIX line, where Git Bash runs `setx.exe`:
`changes environment variables of the user's later sessions`. With `/M` or
`-m`, in any case, it is `changes environment variables for every user`.
Help is `setx` alone and a line whose every argument is a help switch,
`/?` or `-?` (and `//?` in a POSIX line, Git Bash's escape for `/?`), which
print and stay safe; `setx PATH x /?` is not help and is risky.
`launchctl setenv` and `unsetenv` are the same on macOS
([below](#machine-settings-on-macos-and-linux)). In PowerShell, any call of
`[Environment]::SetEnvironmentVariable` is read as the .NET change it is
(`calls .NET to change environment variables`), whatever the name, the value
and the target (`User`, `Machine` or `Process`), and `Set-ItemProperty
HKCU:\Environment` as a change of the registry.

or `/etc/sysconfig/selinux`, whatever
  the program (a redirect, `tee`, `sed -i`, `cp`), a file copied or moved
  into their folder at their name (`cp config /etc/selinux/`, or a name
  that is a pattern or only known when it runs), and a folder copied whole
  that lands on one of those folders (`cp -r selinux /etc/`, `cp -r etc /`),
  a folder's contents among them (`cp -r . /etc/selinux`, whose names may
  be any); any `setsebool` of a boolean and any `semanage` that adds,
  deletes or modifies (`-a`, `-d`, `-m`, `-D`, and `module -r`) or
  `import`s (`-i`, `--input`) (`SELinux`'s policy; `semanage … -l` and
  `export` read it), and `semodule -i`, `-u`, `-r`, `-d` and `-e`, which
  `semanage module` runs (`semodule -l` lists); `aa-disable`
  and `aa-complain` of a profile, `aa-teardown`, and `apparmor_parser -R`
  (`--remove`) and `-C` (`--complain`) (AppArmor); `auditctl -D` (every
  audit rule), `-e` with anything but `1` or `2`, a rule `-a` or `-A` adds
  whose action is `never` or whose list is `exclude` (`-a never,task`, in
  either order), `-d` and `-W` (a rule or a watch deleted), and `-R`
  (rules from a file the line does not show); `sysctl -w`, a `name=value` operand, `-p`,
  `-f` and `--system` (the kernel's settings, such as
  `kernel.randomize_va_space`); `nvram` that sets, deletes or clears a
  variable (`boot-args`). A value only known when it runs is risky.
  `spctl --master-enable`, `spctl --status`, `kext-consent status`, `csrutil
  status`, `setenforce 1`, `getenforce`, `getsebool -a`, `aa-status`,
  `auditctl -l` and `-s`, `sysctl -a` and `sysctl name`, `nvram -p` and
  reading the files are safe.
- **Boot settings.** `grubby` with any option but those that read
  (`--info`, `--default-kernel`, `--default-index`, `--default-title`,
  `--bootloader-probe`), as `grubby --update-kernel ALL --args selinux=0`;
  `efibootmgr` with any option but `-v`, `-q`, `--help` and `--version` (it
  lists the entries alone; `-B` deletes one, `-o` sets the order, `-n` the next);
  `grub-set-default` and `grub-reboot` (and their `grub2-` names) given an
  entry, and `grub-editenv FILE set` and `unset`, which they run
  (`saved_entry`, `next_entry`); `bootctl install`, `update`, `remove`,
  `set-default`, `set-oneshot`, `unlink` and `cleanup`. Each is `changes how
  the computer starts`; `grub-editenv list`, `bootctl status` and `bootctl
  list` read.
- **An option only known when it runs.** Every program these rules read
  takes an argument only known when it runs that may be an option as a
  change: it may be the one that turns a protection off (`spctl $x`,
  `iptables $flag`, `auditctl $flag`, `firewall-cmd $x`, `pfctl $x`,
  `socketfilterfw $x`, `networksetup $x`, `scutil $x`), and the finding
  says what it may do (`may change the firewall with an option only known
  when it runs`, `may change Gatekeeper …`, `may change auditing …`). One
  that is the value of the option before it and quoted (`iptables -s
  "$ip"`, `pfctl -s "$what"`, `auditctl -k "$key"`) is not; outside quotes
  it may split into words, the next of which may be an option, so it is
  risky as below (`iptables -L $chain`, `networksetup -getinfo $service`).
  Only an option known to take a value takes one: never one written with
  `=` (`firewall-cmd --zone=public "$x"`) nor a flag (`firewall-cmd
  --permanent "$x"`, `scutil --dns "$x"`, `systemsetup -getremotelogin
  "$x"` are risky; `firewall-cmd --get-zone-of-interface "$iface"` and
  `networksetup -getinfo "$service"` are safe). One whose known start is
  neither empty nor a `-` (`"app-$name.service"`) cannot be an option.
  `iptables` refuses a second command, so once the line names one (`-A`,
  `-L`, `-P`) an argument only known when it runs cannot add one
  (`iptables -A INPUT "$x" -j DROP` is safe; `iptables -t nat $x` is not);
  but a rule added with no target may take it from such an argument
  (`-jACCEPT`), so `iptables -I INPUT $x` lets everything through, as `-j
  ACCEPT` would. The programs whose
  command word comes first read one only known when it runs as before
  (`systemctl $verb x`, `defaults $verb x`), and `systemctl --user` with an
  argument only known when it runs that may be an option is read as
  system-wide, since that argument may be `--system`.

## The firewall

- **The firewall.** `iptables` and `ip6tables`, and `ebtables` and
  `arptables`, which take the same commands (and their `-legacy` and
  `-nft` builds), with `-F`/`--flush` (`ebtables --init-table` too),
  `-X`/`--delete-chain` or a default
  policy of ACCEPT (`-P chain ACCEPT`, `--policy`) for `INPUT`, `FORWARD` or
  a chain only known when it runs; the chain may be attached (`-PINPUT`,
  `-nPINPUT`, `--policy=INPUT`), and then the policy is the next argument.
  `OUTPUT` accepting is the default, so it is not read. `nft` joins its
  arguments with spaces and reads them as one line, so each command in
  them (split at whitespace, `;` and newlines, whichever argument it is in,
  `nft 'flush ruleset'` as well) is read: `flush ruleset|table|chain` and
  `delete|destroy table|chain` are risky, and so is a `flush`, `delete` or
  `destroy` of an object not known to be a set, map, rule or the like
  (`nft flush $what`), or a command word only known when it runs; `-d` and
  `--debug` take a level, as `-f` and `-I` take a value. Under `-j` or
  `--json` (or a prefix of it, or inside a bundle such as `-aj`) the operands
  are JSON, which is not read, so any `{` or `[` in them is risky
  (`nft -j list ruleset` is safe). `ufw disable`,
  `reset` and `default allow` for `incoming`, `routed`, no direction (which
  means incoming) or an unknown one; `ufw default allow outgoing` is ufw's
  stock default and is safe. `firewall-cmd --panic-on` and
  `--set-default-zone`; `pfctl -d` and `-F` with `all`, `rules` or `nat`,
  which may be abbreviated (`-F a`) and attached (`-Fa`, `-qFrules`), or
  with a modifier only known when it runs; `socketfilterfw --setglobalstate
  off`. Adding or deleting one rule, `-P chain DROP`, listing, `ufw allow`,
  `ufw enable` and `firewall-cmd --panic-off` are safe. Long options may be
  abbreviated as `getopt_long` programs take them (`iptables --fl`), and
  `firewall-cmd` takes any unique prefix too (`--set-default=trusted`).
- **A ruleset loaded whole** replaces the firewall's rules (`replaces the
  firewall's rules`): `nft -f FILE` and `nft -i`, `iptables-restore`,
  `ip6tables-restore`, `ebtables-restore` and `arptables-restore` (and their
  `-legacy` and `-nft` builds) given a file operand or reading their input,
  and `pfctl -f` (`netsh advfirewall import` is in [The Windows
  firewall](rules.md#the-windows-firewall)). A file is not read, its content
  is not in the line, so a load of one is risky. A load from the input is
  read when the line shows all of it: a here-string or here-document of
  plain text, or a stage before it whose programs are all `echo`, `printf`
  or a `cat` that passes on plain text fed to it, read as the database
  clients read theirs (`drop_data`). It stays safe only when the text adds
  nothing: for `nft`, commands that all `list` (a `#` that starts a word
  comments out the rest of a line that has no quote in it); for a restore,
  blank and comment lines only, since a table named in it, even with no
  rule, is flushed. A file redirected onto it (`iptables-restore <
  rules.v4`), a text only known when it runs, any other program before it
  (`cat rules.nft | nft -f -`, `curl … | iptables-restore`), and an input
  the line does not show at all (`iptables-restore` alone, whose input
  comes from outside the line) are risky. pf replaces its rules with
  whatever it loads, an empty file included, so every `pfctl -f` is
  risky. A load that only checks is safe: `pfctl -n`, `nft -c`/`--check`
  and `iptables-restore -t`/`--test`. `iptables-restore -h`/`--help` and
  `-V`/`--version`, `iptables-restore-translate` and `iptables-save` load
  nothing.
- **A rule that lets everything in** opens the firewall as an ACCEPT
  policy does (`lets everything through the firewall`). For `iptables` (and
  `ebtables`, `arptables`): a rule added with `-A`, `-I` or `-R` to `INPUT`,
  `FORWARD` or a chain only known when it runs, whose target (`-j`) is
  `ACCEPT` (in any case) or only known when it runs, and that matches
  everything: no match at all, or only a source or destination of anywhere
  (`-s`, `--src`, `-d`, `--dst`), an interface of `+`, which names every
  one (`-i +`, `-o +`), a protocol that reaches every service (`all`, `0`,
  `tcp`, `udp`) or `-m comment`; counters to start from (`-c PKTS BYTES`,
  `--set-counters`) are not a match. An address is anywhere when its mask
  keeps none of it, whatever the address before the mask: a prefix length
  of 0 (`0.0.0.0/0`, `0/0`, `::/0`, `1.2.3.4/0`, `0.0.0.0/00`) or a mask of
  zeros (`10.0.0.0/0.0.0.0`); `any` and `anywhere` are too. Any other
  match (`-i lo`, `-i eth+`, `--dport 22`, `-m conntrack`, `-p icmp`, `!`)
  narrows the rule, and so does an argument only known when it runs (`-s
  "$ip"`), as for the other values of a rule (outside quotes it may split
  into an option, see below); `-D`, `-C`, `-g` and `OUTPUT`
  are not read. For
  `firewall-cmd`: a zone or policy whose target is set to `ACCEPT` or a
  target only known when it runs (`--set-target`), and a source of anywhere
  or one only known when it runs (`--add-source`) added to the `trusted`
  zone or a zone only known when it runs; a source added to another zone,
  or to the default zone (no `--zone`), only moves it between zones. For
  `nft`: `policy accept` (or a policy only known when it runs) in a chain
  whose hook is not `output` or `postrouting` and whose type is not `nat`
  or `route`, which do not filter (`nft add chain ip nat prerouting '{ type
  nat hook prerouting priority -100; policy accept; }'` is safe). The hook
  and type are the chain's own: what a chain says ends with the command it
  is in (a `;` inside its braces does not end it) or at the next `chain`
  word, so a hook named for one chain does not carry over to another on the
  line. And a rule added with `add`, `insert` or `replace rule [FAMILY]
  TABLE CHAIN` to a chain named `input` or `forward` (in any case) or only
  known when it runs, whose statements are `accept` and only `counter`,
  `log`, a `comment`, an address match of anywhere (`ip saddr 0.0.0.0/0`)
  and where it goes (`handle N`, `position N`, `index N`): `nft insert rule
  inet filter input accept` is risky, `nft add rule inet filter input tcp
  dport 22 accept` safe. Any other statement narrows it, and so does a word
  only known when it runs. A rule written inside a chain's braces in a
  table's definition is not read. For `ufw`: `allow` (also after `insert N`, `prepend` or
  `route`) with `from` or `to` and nothing but `in`, a `from` and `to` of
  anywhere (`any`, or a mask that keeps none of the address, as for
  `iptables`) or only known when it runs, `proto`
  of every service or only known when it runs, `log` and `comment`; a port,
  an interface, an application or `out` narrows it (`ufw allow 22`, `ufw
  allow from any to any port 22`). `iptables -A INPUT -j ACCEPT` was safe
  before, read as a rule after others that may drop; with a policy of DROP
  and no rule after it that drops, it opens the machine, so it is risky.
- **firewalld's direct interface** hands iptables its arguments:
  `firewall-cmd --direct --passthrough FAMILY ARGS` (and
  `--add-passthrough`) is read as `iptables ARGS` whatever the family
  (`ipv4`, `ipv6`, `eb`), and `--direct --add-rule FAMILY TABLE CHAIN
  PRIORITY ARGS` as `iptables -t TABLE -I CHAIN ARGS`: `firewall-cmd
  --direct --passthrough ipv4 -F` is risky, `--passthrough ipv4 -L` is
  safe.

## Services the system runs

- **Services the system runs.** `systemctl disable` and `mask`, unless
  `--user` is the last of `--user`, `--system` and `--global`; `launchctl bootout`,
  `unload`, `remove` and `disable`. The one thing read as the workspace's own
  is a plist inside the workspace: `launchctl unload ./x.plist` and
  `launchctl bootout gui/501 ./x.plist` are safe, `bootout gui/501/com.x`
  (a label), `bootout system/…`, and any plist in `/Library/LaunchDaemons` or
  `~/Library/LaunchAgents` are not. A domain only known when it runs is a
  user's when what it starts with says so (`gui/$UID`, `user/$(id -u)`), and
  may be `system` otherwise (`$domain`). `launchctl config system|user KEY
  VALUE` sets what launchd starts services with, for good, and is risky
  (`changes how the system starts services`). `launchctl setenv NAME VALUE`
  and `launchctl unsetenv NAME` change what launchd gives every process it
  starts for the user from then on, a `PATH` or a `DYLD_INSERT_LIBRARIES`
  among them, and are risky (`changes environment variables of the user's
  later sessions`), with `sudo` or without; with no operand they print a
  usage and are safe, and `launchctl getenv NAME` and `launchctl export`
  only read. `launchctl unload -D domain` unloads
  every plist in that search path (`-D system`, `-D all`), so it is risky
  whatever the domain. A command word only known when it runs
  (`systemctl $verb x`) is risky. `systemctl` options that take a value
  (`-t`, `--message`, `--capsule`, `--what`, `--timestamp`, `--image`,
  `--legend` and the like, also abbreviated) do not count as the verb, and
  are not read as `--user` or `--system` either: one walk of the arguments
  skips the values and finds those two (`systemctl -p --user disable x` is
  a system-wide disable). `timedatectl -p NTP set-ntp false` skips its
  `-p`/`--property` value the same way. The other init systems are read the
  same way: `rc-update del` (or `delete`, or a verb only known when it runs),
  `update-rc.d name disable` or `remove`, and `chkconfig name off` or
  `chkconfig --del name` (`-d` on SUSE, with `--level` skipped) take a service out of what
  starts at boot, as `systemctl disable` does, whatever the service;
  `rc-update add`, `update-rc.d name defaults` or `enable` and `chkconfig
  name on` are safe. Some `systemctl` verbs change many units at once:
  `isolate` starts a target and stops every unit it does not want, so it is
  risky whatever the target (and also `stop_system` for `poweroff`,
  `reboot`, `halt`, `kexec`, `soft-reboot`, `rescue`, `emergency`,
  `shutdown`, `exit`, `final` and the runlevels that are their aliases,
  `runlevel0`, `runlevel1` and `runlevel6`, as `systemctl poweroff` and
  `rescue` are), and without a target it is an error and safe;
  `set-default` to a target other than `graphical`, `multi-user` or the
  runlevels that alias them (`runlevel2` to `runlevel5`), with or without
  `.target`, or to one only known when it runs, changes what the computer boots into;
  `preset-all` enables and disables units by the preset files. `edit`,
  `revert` and `preset` of a unit that protects the machine (below), a
  pattern or a unit only known when it runs change how that protection
  runs; of any other unit (`systemctl edit nginx`) they are safe, as is
  `get-default`. These follow `--user` as `disable` does: `systemctl --user
  isolate x.target` changes only the user's own session and is safe.

## Stopping a service

- **Stopping a service.** `systemctl stop`, `systemctl kill` and `service …
  stop` are safe, because `stop docker` is a common development step, and
  `stop` is not a change to what the system runs at boot; `launchctl stop` and `start`,
  `restart`, `enable` and `reload` are safe too. One exception is a unit or
  label that runs a process the system needs (`systemctl stop systemd-logind`,
  `launchctl kill TERM system/com.apple.WindowServer`), which is `stop_system`
  as stopping the process is (see
  [Stopping processes by name](rules.md#stopping-processes-by-name)). The other is a unit
  that protects the machine (the firewalls, `apparmor`, `auditd`,
  `fail2ban` and the antivirus and endpoint daemons listed below), whose
  stopping is the same
  as turning that protection off, so it is risky. `systemctl kill` sends
  SIGTERM by default, which ends the daemon as `stop` does (and `auditd`
  refuses `stop`, so `kill` is how it is stopped), so it is read through the
  same rule: `systemctl kill firewalld`, `kill -s KILL auditd` and `kill
  'fire*'` are risky, `kill docker` is safe. `systemctl` matches a
  unit name holding `*`, `?` or `[` against the loaded units, so a pattern
  is tested against the units that protect the machine, the slices that
  hold every system service (`system.slice`, `-.slice`) and the units it
  needs: one that may match a protecting unit or such a slice
  (`systemctl stop 'firewall*'`, `'*'`, `'clamd@*'`, `'ufw.*'`,
  `'*.slice'`) is risky, and so is one given to any other
  service manager (`sv down /etc/service/*`, `cd /etc/service && sv down
  *`), which the shell expands against the files. A unit is matched by its
  name, its name with `.service`, and the name before its instance, without
  case; a `[…]` set counts as any one character and a brace list the shell
  expands (`{ufw,nginx}`) as a `*`. A pattern whose reading may differ
  from `fnmatch`'s may match any name: one with a `\` (`'u\fw*'`), a
  class in a set (`'[[:alpha:]]fw'`, `[[=u=]]`, `[[.u.]]`), or a set whose
  first member is `]` (`'[]u]fw'`, `'[!]]fw'`). One that may match a unit
  the system needs (`'systemd-logi*'`), or a unit the sessions, the
  machines or systemd run in (`user.slice`, `user-1000.slice`,
  `user@1000.service`, `session-3.scope`, `init.scope`, and a pattern that
  may match one, as `'user*'` and `'*.scope'`), is `stop_system`; one that
  matches none (`systemctl stop 'docker*'`) is everyday work. Stopping
  `system.slice` by its name `stops every system service`.
  An action stops the service when it is `stop`, a BSD spelling of it
  (`onestop`, `forcestop`, `faststop`, `quietstop`), `force-stop`, `kill`,
  or one of the actions the firewall and `AppArmor` scripts take their
  protection down with, `flush` (`service netfilter-persistent flush`) and
  `teardown` (`service apparmor teardown`). An action disables the service
  when it is FreeBSD's `disable` or `delete`, alone or after a prefix
  `rc.subr` reads (`one`, `force`, `fast`, `quiet`): `service sshd
  onedisable` writes `sshd_enable="NO"` to `rc.conf`, as `sysrc
  sshd_enable=NO` does, and `delete` removes it, as `sysrc -x` does, so
  either is `system_settings` whatever the service, as `systemctl disable`
  is. For `service name action`, an action only known when it runs may be a
  stop or a disable, so it is `system_settings` (`service nginx $action`,
  `changes a system service only known when it runs`), and also what a stop
  of that name is (`service sshd $action` is `stop_system` too). FreeBSD's
  `-j jail` and `-E var=value` take a value, so the name and the action are
  the words after it (`service -j jail sshd onedisable`, `service -jjail
  sshd onedisable`); a word only known when it runs before them may be such
  an option and the word after it its value, so the name and the action may
  be the words after either (`service $opt sshd onedisable`). Every other
  service manager is read as `service`, a disable included (`invoke-rc.d
  nginx disable`, `/usr/local/etc/rc.d/nginx onedisable`): a program run
  from an init script folder (`/etc/init.d`, `/etc/rc.d/init.d`,
  `/etc/rc.d`, `/usr/local/etc/rc.d`),
  placed where it lands so that `cd /etc/init.d && ./ufw stop` is the same
  as `/etc/init.d/ufw stop`, is the service of its name with its first
  operand as the action. So is the script a shell runs (`sh
  /etc/init.d/ufw stop`, `bash -x …`, and `cd /etc/init.d && sh ufw stop`,
  since a shell reads a script named without a folder from the working
  folder) or the line sources (`. /etc/init.d/ufw stop`, `source …`), the
  operands after it being the script's; a shell given `-c` runs a line,
  which is read as one. `invoke-rc.d name action` and `rc-service name
  action` (whose `-e` and `-r` take a name) read the same, except that
  `invoke-rc.d --query` only asks whether the action would be allowed and
  `rc-service -U` (`--user`) runs the user's own services, as `systemctl
  --user` does; runit's `sv
  command service...` stops each service when the command is `stop`,
  `shutdown`, `force-stop`, `force-shutdown`, or starts with the letters
  `sv` reads as down, exit or pause (`d`, `D`, `x`, `X`, `e`, `E`, `p`), or
  is only known when it runs, and a service given as a folder
  (`/etc/service/ufw`) is the last part. A folder named from inside it
  (`.`, `..`, `./`, `sshd/.`) is placed where it lands from where the line
  is, and the service is that folder's last part: `cd /etc/service/sshd &&
  sv down .` is `sv down sshd`, and from a folder only known when it runs
  (`cd $dir && sv down .`) the service is only known when it runs too. s6's
  `s6-svc` names its folders the same way. `/etc/init.d/nginx restart`,
  `rc-service docker stop` and `sv down nginx` are safe; `/etc/init.d/ssh
  stop` and `sv down sshd` are `stop_system`. The protecting units are the
  firewalls (`firewalld`, `ufw`, `nftables`, `iptables`, `ip6tables`,
  `netfilter-persistent`, and the BSDs' `pf` and `ipfw`), `apparmor`,
  `auditd`, `fail2ban`, and the common antivirus and endpoint daemons
  (`clamav-daemon`, `clamav-freshclam`, `clamav-clamd`, `clamd`,
  `freshclam`, `mdatp`, `falcon-sensor`, `sentinelone`, `osqueryd`,
  `wazuh-agent`, `ossec`); a unit is compared without `.service` and
  without its instance (`clamd@scan`). Stopping the daemon's process is the
  same: `killall` and `pkill` of a name that is, or a pattern that matches,
  `auditd`, `firewalld`, `clamd`, `freshclam`, `mdatp`, `wdavdaemon`,
  `falcon-sensor`, `falcond`, `osqueryd`, `wazuh-agentd`, `sentineld`,
  `ossec-agentd`, or on a Mac `socketfilterfw`, `syspolicyd`, `XProtect`,
  `XprotectService`, `endpointsecurityd`, `com.crowdstrike.falcon.Agent`
  and Little Snitch's daemon and network extension, is `system_settings`
  (`pkill firewalld`, `killall auditd`, `pkill audit`, and `pkill agent`,
  which matches `wazuh-agentd`). `pkill -f` also searches the command
  lines these daemons usually run with (`/usr/sbin/firewalld --nofork
  --nopid`), so a pattern that runs past a name into its arguments
  (`pkill -f 'auditd '`) is risky too. `ufw` and `apparmor` are left out,
  since neither runs as a process (`ufw` loads the rules and exits,
  AppArmor lives in the kernel), and so is `fail2ban-server`: `pkill`
  searches each name for its pattern, and `pkill app` and `pkill server`
  are everyday work. Each pattern is read once for the processes the
  system needs and the ones that protect it, as a line may give thousands.
  `launchctl kill` and `stop` of a daemon that protects a Mac are a
  bootout of it: a label that is, or starts with and a dot, `com.apple.alf`
  (the application firewall), `com.apple.auditd`, `com.apple.syspolicyd`
  (Gatekeeper), `com.apple.xprotect`, `com.apple.xprotectframework`,
  `com.apple.endpointsecurity`,
  `com.crowdstrike`, `com.microsoft.wdav`, `com.sentinelone` or
  `at.obdev.littlesnitchd`, without case (`launchctl kill 9
  system/com.apple.alf`, `launchctl stop com.apple.XProtect.daemon.scan`).
  A `kill` whose ids come from a substitution (`kill $(pidof auditd)`) is
  `stop_unknown`, as every such `kill` is.

## Other service managers

- **Other service managers.** The rest are read through the same two
  verbs: a stop is a stop of each service it names, judged by the names
  above (one that protects the machine is `system_settings`, one the system
  needs `stop_system`, one only known when it runs `system_settings`, any
  other safe), and taking a service out of what starts at boot is
  `system_settings` whatever the service, as `systemctl disable` is.
  OpenBSD's `rcctl stop` stops each daemon, and `rcctl disable`, `rcctl set
  daemon status off` disables it; a command, a variable or a value of `set
  status` only known when it runs may be either, and `start`, `restart`,
  `check`, `ls`, `get` and `enable` are safe, as is `rcctl set daemon flags
  NO`, which `rcctl` refuses. FreeBSD's
  `sysrc` disables a service when it sets a `NAME_enable` to anything
  `rc.subr` does not read as on (`YES`, `TRUE`, `ON`, `1`, without case),
  changes one with `+=` or `-=`, or removes one (`-x`, `-X`); a word only
  known when it runs may be such an assignment unless what is known of it
  names another variable, and an option only known when it runs may be `-x`.
  `sysrc -c` only checks, and `sysrc -f FILE` of a file in the workspace is
  the workspace's own (a file elsewhere, or only known when it runs, is not,
  nor is any under `-R` or `-j`, where `sysrc` runs again in that root or
  jail and reads the file there).
  s6's `s6-svc` stops each service folder under `-d` or `-D`, and under
  `-p`, `-P` or `-s STOP` (a pause freezes it, as runit's `sv pause` does),
  or an option only known when it runs; `-u`, `-r`, `-l` and the signals
  that end the process, which s6 starts again, are safe, unless `-O`, `-o`
  or `-Q` says not to start it again: then a signal that ends it (any but
  `CONT` and `WINCH`) or a restart stops it (`s6-svc -Ot`). `s6-rc -d change` (or `-D`, or
  `stop`) stops each service, `-a` adds every service that is up (`stops
  every system service`), `-p` takes down every service it is not given,
  as `isolate` does, and `-n` is a dry run. `dinitctl stop` and `release`
  stop each service, `signal SIG service` is read as `systemctl kill`,
  `disable` disables it, and `shutdown` is `stop_system`; `-u` (`--user`)
  is the user's own instance unless a later `-s` (`--system`), a socket
  (`-p`, `--socket-path`), which `dinitctl` uses whatever `-u` says, or an
  argument only known when it runs may name the system's. `insserv -r`
  (`--remove` or a prefix of it, or an option only known when it runs)
  takes a script out of the boot sequence, unless `-n` makes it a dry run.
  The legacy `update-rc.d name stop NN runlevel... .` disables the service
  when a stop group names a runlevel the system runs in (`2` to `5`, or
  `S`), one only known when it runs, or none (`update-rc.d ssh stop`); stopping it in `0`, `1` and `6`,
  as the old default did, is safe. A script run from a runlevel folder
  (`/etc/rc0.d` to `/etc/rc6.d`, `/etc/rcS.d`, and the same under
  `/etc/rc.d`) is the init script its link names, without the `S` or `K`
  and the number that order it: `/etc/rc2.d/K01ssh stop` is `stop_system`
  as `/etc/init.d/ssh stop` is. Renaming or linking one (`mv
  /etc/rc2.d/S01ssh /etc/rc2.d/K01ssh`) is already a write to a system
  folder. Homebrew's `brew services stop` and `kill` (or a command only
  known when it runs) stop each formula's service, and `--all` every one
  it runs, any of which may protect the machine: `brew services stop
  postgresql` is safe, `brew services stop fail2ban` and `brew services stop
  --all` are not. A subcommand only known when it runs may be `services`
  and what follows it its command and formulas, so `brew $cmd services
  stop postgresql` (and any `brew $cmd`) `changes a system service only
  known when it runs`. `nsenter` is a wrapper: what it runs in the init
  process's namespaces is judged (`nsenter -t 1 -a systemctl stop sshd` is
  `stop_system`; see [Wrappers and scripts](wrappers-and-scripts.md#wrappers-and-scripts)).

## Backups and machine-wide preferences

- **Backups.** `tmutil delete`, `deletelocalsnapshots`, `deleteinprogress`,
  `thinlocalsnapshots`, `disable`, `disablelocal` and `removedestination`;
  `listbackups`, `status`, `startbackup` and `enable` are safe.
- **Machine-wide preferences.** `defaults delete <domain>` with no key,
  `defaults import` (the reason says "deletes" for a delete with no key and
  "replaces" for an import), and any `defaults write`, `delete`, `import` or
  `rename` whose domain is a path in a system folder
  (`/Library/Preferences/…`); `pmset` with `-a`, `-b`, `-c` or `-u`, or with
  any first operand but the actions that only act or read (`sleepnow`,
  `displaysleepnow`, `touch`, `noidle`, `boot`), because the flag is
  optional in `pmset sleep 0` and the operand is then a setting; `-g` reads;
  `networksetup` and `systemsetup` options that start `-set`, `-add`,
  `-remove`, `-create`, `-delete`, `-rename`, `-duplicate`, `-order`,
  `-import`; `scutil --set`; `hostnamectl set-…` and `timedatectl set-…`,
  and the verbs `hostnamectl` has since systemd 249 (`hostname`,
  `icon-name`, `chassis`, `deployment`, `location`) when given a value
  (`hostnamectl hostname newname`; with none they print); `hostname name`
  and `hostname -F`. A key that keeps a protection on is not an
  application's own: writing, deleting or renaming `LSQuarantine` of
  `com.apple.LaunchServices` (or its file), which has Gatekeeper check what
  is downloaded, or a key only known when it runs there, is risky (`changes
  the quarantine of downloaded files`). An application's own keys
  (`defaults write com.example.app key value`, `defaults delete com.apple.dock
  persistent-apps`), a path in the user's own folder, `defaults read`,
  `pmset -g` and the `-get`/`-list` options are safe. A domain given as a
  path in the workspace is a file of the workspace's own, whatever the verb
  (`defaults delete ./Info.plist`, `defaults import ./Info.plist x.plist`).

`sv` is read in POSIX shells only: in PowerShell it is `Set-Variable`. pwsh
on Linux and macOS runs the native `hostname` and `service`, so they are
read in PowerShell as in POSIX (`hostname newname` and `service ufw stop`
are risky there too); in cmd, `hostname` is Windows' own, which sets
nothing, and there is no `service`. An init script is read in PowerShell too
(`& '/etc/init.d/ufw' stop`, `Start-Process /etc/init.d/ufw stop`), since pwsh
on Linux runs a path under `/etc/init.d` as the script it is; cmd never does.

An argument of any of these programs that is only known when it runs and
may be an option (see [Values only known when they
run](unknown-values.md#values-only-known-when-they-run)) may be the option that changes a
setting, so a line in which the program's own reading finds nothing is
`system_settings` all the same ("may change a machine setting with an option
only known when it runs"): `iptables -A INPUT -s $ip -j DROP`, `iptables -L
$chain`, `networksetup -getinfo $service`. Where the program's own reading
takes such an argument as a possible option, its finding says what that
option may do instead (`iptables $flag` and `iptables "-$F"` "may change the
firewall with an option only known when it runs", `spctl $x` "may change
Gatekeeper …"). Quoted with nothing before it, it is one
word, a value (`iptables -A INPUT -s "$ip" -j DROP` is safe). `service`,
`launchctl` and the other service managers take no option that changes what
their words do, and their own reading judges each word, an unknown one
included (`service $name status` is safe, and `service nginx $action`
is the stop or disable it may be).

