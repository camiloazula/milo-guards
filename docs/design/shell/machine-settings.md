# Machine settings on macOS and Linux

Part of [the shell guard's design](../shell.md).

This page covers `system_settings`: changes to the machine that `sudo` does
not show. Those are security switches, boot settings, the account and
sudoers files, the firewall, the services the system runs, backups and
machine-wide preferences. The guard keeps to what is system-wide or turns
protection off.

## Read this first

This page is long: it is the reference for `system_settings` on macOS and Linux, family by family.
Each row says whether a newcomer reads the section in the first hour, or keeps it as reference for a change that touches its subject.

| Section | What it holds | Read |
| --- | --- | --- |
| [Security switches and boot settings](#security-switches-and-boot-settings) | The switches that turn a protection off, the account and sudoers files, boot settings, and an option that is dynamic | First hour |
| [The firewall](#the-firewall) | Rules flushed or opened, a ruleset loaded whole, a rule that lets everything in | Reference |
| [Services the system runs](#services-the-system-runs) | Disabling a service, and the `systemctl` verbs that change many units | First hour |
| [Stopping a service](#stopping-a-service) | Which stops are safe, patterns of units, the units that protect the machine | Reference |
| [Other service managers](#other-service-managers) | `rcctl`, `sysrc`, s6, dinit, `insserv`, runlevel folders, Homebrew and `nsenter` | Reference |
| [Backups and machine-wide preferences](#backups-and-machine-wide-preferences) | `tmutil` backups, `defaults`, `pmset` and other machine-wide preferences, these programs in each shell, and arguments that may be options | Reference |
| [Environment variables of later sessions](#environment-variables-of-later-sessions) | `setx`, `launchctl setenv` and the variables every later program starts with | Reference |

Contents:

- [Security switches and boot settings](#security-switches-and-boot-settings)
- [The firewall](#the-firewall)
- [Services the system runs](#services-the-system-runs)
- [Stopping a service](#stopping-a-service)
- [Other service managers](#other-service-managers)
- [Backups and machine-wide preferences](#backups-and-machine-wide-preferences)
- [Environment variables of later sessions](#environment-variables-of-later-sessions)

`system_settings` also covers the changes to the machine that `sudo` does
not show. The guard keeps to what is system-wide or turns protection off.
Reading a setting, and a user's own settings, stay safe. There are two
exceptions, which change what every later program of the user starts with:

- `launchctl config user`;
- `launchctl setenv` (and `unsetenv`).

Callers treat the rule as one of their strictest. So each family below was
added on that test.

## Security switches and boot settings

### Security switches

These turn a protection off, and are risky:

| Protection | Commands |
| --- | --- |
| Gatekeeper | `spctl --master-disable`, `--global-disable` and `--disable`; `spctl --add`, a rule that lets what it names pass Gatekeeper's check; `spctl developer-mode enable-terminal`, so the terminal's programs skip Gatekeeper |
| Kernel extensions | `spctl kext-consent disable` and `add`, so kernel extensions load without the user's consent |
| System Integrity Protection | `csrutil disable`, `authenticated-root disable` and `enable --without …` |
| SELinux | `setenforce` to anything but `1` or `Enforcing`; a write to its config files ([settings files](#settings-files)); `setsebool` and `semanage` (below); `semodule -i`, `-u`, `-r`, `-d` and `-e`, which `semanage module` runs |
| AppArmor | `aa-disable` and `aa-complain` of a profile, `aa-teardown`, and `apparmor_parser -R` (`--remove`) and `-C` (`--complain`) |
| Auditing | `auditctl` (below) |
| The kernel's settings | `sysctl -w`, a `name=value` operand, `-p`, `-f` and `--system`, for settings such as `kernel.randomize_va_space` |
| Firmware variables | `nvram` that sets, deletes or clears a variable (`boot-args`) |

SELinux's config files are `/etc/selinux/config` and
`/etc/sysconfig/selinux`. They are two of the
[settings files](#settings-files).

Any `setsebool` of a boolean changes SELinux's policy. So does any
`semanage` that adds, deletes or modifies (`-a`, `-d`, `-m`, `-D`, and
`module -r`), or that imports (`-i`, `--input`). Those change `SELinux`'s
policy. But `semanage … -l` and `export` read it, and `semodule -l` lists.

`auditctl` turns auditing off with these:

- `auditctl -D`, which deletes every audit rule;
- `-e` with anything but `1` or `2`;
- a rule `-a` or `-A` adds whose action is `never`, or whose list is
  `exclude`: `-a never,task`, in either order;
- `-d` and `-W`, which delete a rule or a watch;
- `-R`, which loads rules from a file the line does not show.

A dynamic value is risky.

These are safe:

- `spctl --master-enable`, `spctl --status`, `kext-consent status`;
- `csrutil status`;
- `setenforce 1`, `getenforce`, `getsebool -a`;
- `aa-status`;
- `auditctl -l` and `-s`;
- `sysctl -a` and `sysctl name`;
- `nvram -p`;
- reading the files.

### Settings files

A write to one of these files is a setting, and `overwrite` is found beside
it:

| File | Reason |
| --- | --- |
| `/etc/selinux/config`, `/etc/sysconfig/selinux` | `changes SELinux settings` |
| `/etc/passwd`, `group`, `shadow`, `gshadow`, `master.passwd` | `changes user accounts or groups` |
| `/etc/sudoers`, anything below `/etc/sudoers.d`, `/etc/doas.conf` | `changes who may run as root` |

macOS keeps `/etc` below `/private`, so `/private/etc` is read as `/etc`.
These count as writes to them:

- any write, whatever the program: a redirect, `tee`, `sed -i`, `cp`;
- a file copied or moved into their folder at their name:
  `cp config /etc/selinux/` or `cp /tmp/passwd /etc/`;
- in an SELinux folder, also a name that is a pattern or dynamic. Straight
  into `/etc` the name must be written out, so `cp conf/*.conf /etc/` is not
  one;
- any file copied or moved into `/etc/sudoers.d`;
- a dynamic file name written below `/etc/sudoers.d/`
  (`tee /etc/sudoers.d/$USER`);
- a folder copied whole that lands on one of those folders:
  `cp -r selinux /etc/`, `cp -r etc /`;
- a folder's contents among them: `cp -r . /etc/selinux`, whose names may be
  any.

Reading one is safe: `cat /etc/passwd`, `cp /etc/passwd /tmp/p`.

### Boot settings

Each of these is `changes how the computer starts`:

- `grubby` with any option but those that read. Those are `--info`,
  `--default-kernel`, `--default-index`, `--default-title` and
  `--bootloader-probe`. An example is
  `grubby --update-kernel ALL --args selinux=0`.
- `efibootmgr` with any option but `-v`, `-q`, `--help` and `--version`.
  Alone it lists the entries. `-B` deletes one, `-o` sets the order, and
  `-n` the next.
- `grub-set-default` and `grub-reboot` (and their `grub2-` names) given an
  entry;
- `grub-editenv FILE set` and `unset`, which those run: `saved_entry`,
  `next_entry`;
- `bootctl install`, `update`, `remove`, `set-default`, `set-oneshot`,
  `unlink` and `cleanup`.

`grub-editenv list`, `bootctl status` and `bootctl list` read.

### A dynamic option

Every program these rules read may take a dynamic argument, which may be an
option. Such an argument counts as a change, since it may be the
option that turns a protection off. Examples are `spctl $x`, `iptables $flag`,
`auditctl $flag`, `firewall-cmd $x`, `pfctl $x`, `socketfilterfw $x`,
`networksetup $x`, `scutil $x`. The finding says what it may do:
`may change the firewall with an option only known when it runs`,
`may change Gatekeeper …`, `may change auditing …`.

Some such arguments are not options:

- the value of the option before it, quoted: `iptables -s "$ip"`,
  `pfctl -s "$what"`, `auditctl -k "$key"`. Outside quotes it may split into
  words,
  the next of which may be an option. So it is risky as below:
  `iptables -L $chain`, `networksetup -getinfo $service`.
- one whose known start is neither empty nor a `-`: `"app-$name.service"`.

Only an option known to take a value takes one. Never one written with `=`
(`firewall-cmd --zone=public "$x"`), nor a flag:

- `firewall-cmd --permanent "$x"`, `scutil --dns "$x"` and
  `systemsetup -getremotelogin "$x"` are risky;
- `firewall-cmd --get-zone-of-interface "$iface"` and
  `networksetup -getinfo "$service"` are safe.

`iptables` refuses a second command. So once the line names one (`-A`, `-L`,
`-P`), a dynamic argument cannot add one. Thus `iptables -A INPUT "$x" -j DROP`
is safe, but `iptables -t nat $x` is not. A rule added
with no target may take it from such an argument (`-jACCEPT`). So
`iptables -I INPUT $x` lets everything through, as `-j ACCEPT` would.

The programs whose command word comes first read a dynamic argument as their
command word: `systemctl $verb x`, `defaults $verb x`.
A `systemctl --user` with a dynamic argument that may be an
option is read as system-wide, since that argument may be `--system`.

## The firewall

### Rules flushed or opened

These programs take the same commands:

- `iptables` and `ip6tables`;
- `ebtables` and `arptables`;
- their `-legacy` and `-nft` builds.

They are risky with any of these:

- `-F`/`--flush`, and `ebtables --init-table` too;
- `-X`/`--delete-chain`;
- a default policy of ACCEPT (`-P chain ACCEPT`, `--policy`) for `INPUT`,
  `FORWARD`, or a dynamic chain.

The chain may be attached (`-PINPUT`, `-nPINPUT`, `--policy=INPUT`). Then
the policy is the next argument. `OUTPUT` accepting is the default, so it is
not read.

`nft` joins its arguments with spaces, and reads them as one line. So each
command in them is read, split at whitespace, `;` and newlines, whichever
argument it is in. `nft 'flush ruleset'` is read as well. These are risky:

- `flush ruleset|table|chain`;
- `delete|destroy table|chain`;
- a `flush`, `delete` or `destroy` of an object not known to be a set, map,
  rule or the like: `nft flush $what`;
- a dynamic command word.

`-d` and `--debug` take a level, as `-f` and `-I` take a value. Under `-j`
or `--json` the operands are JSON, which is not read. That holds for a
prefix of it, or inside a bundle such as `-aj`. So any `{` or `[` in them is
risky. `nft -j list ruleset` is safe.

Other firewalls are risky with these:

- `ufw disable`, `reset`, and `default allow` for `incoming`, `routed`, no
  direction (which means incoming), or an unknown one.
  `ufw default allow outgoing` is ufw's stock default, and is safe.
- `firewall-cmd --panic-on` and `--set-default-zone`;
- `pfctl -d`, and `-F` with `all`, `rules` or `nat`, or with a dynamic
  modifier. The modifier may be abbreviated (`-F a`), and attached
  (`-Fa`, `-qFrules`).
- `socketfilterfw --setglobalstate off`.

These are safe: adding or deleting one rule, `-P chain DROP`, listing,
`ufw allow`, `ufw enable` and `firewall-cmd --panic-off`.

Long options may be abbreviated, as `getopt_long` programs take them
(`iptables --fl`). `firewall-cmd` takes any unique prefix too
(`--set-default=trusted`).

### A ruleset loaded whole

**A ruleset loaded whole** replaces the firewall's rules:
`replaces the firewall's rules`. These load one:

- `nft -f FILE` and `nft -i`;
- `iptables-restore`, `ip6tables-restore`, `ebtables-restore` and
  `arptables-restore`, and their `-legacy` and `-nft` builds, given a file
  operand or reading their input;
- `pfctl -f`.

`netsh advfirewall import` is in [The Windows
firewall](rules.md#the-windows-firewall).

A file is not read, since its content is not in the line. So a load of one
is risky.

A load from the input is read when the line shows all of it. Such a load is a
here-string or here-document of plain text. It is also a stage before it
whose programs are all `echo`, `printf`, or a `cat` that passes on plain text
fed to it. These are read as the database clients read theirs (`drop_data`).
The load stays safe only when the text adds nothing:

- for `nft`, commands that all `list`. A `#` that starts a word comments out
  the rest of a line that has no quote in it.
- for a restore, blank and comment lines only, since a table named in it,
  even with no rule, is flushed.

These are risky:

- a file redirected onto it: `iptables-restore < rules.v4`;
- a dynamic text;
- any other program before it: `cat rules.nft | nft -f -`,
  `curl … | iptables-restore`;
- an input the line does not show at all: `iptables-restore` alone, whose
  input comes from outside the line.

pf replaces its rules with whatever it loads, an empty file included. So
every `pfctl -f` is risky.

A load that only checks is safe: `pfctl -n`, `nft -c`/`--check` and
`iptables-restore -t`/`--test`. `iptables-restore -h`/`--help` and
`-V`/`--version`, `iptables-restore-translate` and `iptables-save` load
nothing.

### A rule that lets everything in

**A rule that lets everything in** opens the firewall, as an ACCEPT policy
does: `lets everything through the firewall`.

**iptables** (and `ebtables`, `arptables`). A rule is such a rule when all
of these hold:

- it is added with `-A`, `-I` or `-R` to `INPUT`, `FORWARD`, or a dynamic chain;
- its target (`-j`) is `ACCEPT` (in any case), or dynamic;
- it matches everything.

A rule matches everything when it has no match at all, or only these:

- a source or destination of anywhere: `-s`, `--src`, `-d`, `--dst`;
- an interface of `+`, which names every one: `-i +`, `-o +`;
- a protocol that reaches every service: `all`, `0`, `tcp`, `udp`;
- `-m comment`.

Counters to start from (`-c PKTS BYTES`, `--set-counters`) are not a match.

An address is anywhere when its mask keeps none of it, whatever the address
before the mask:

- a prefix length of 0: `0.0.0.0/0`, `0/0`, `::/0`, `1.2.3.4/0`,
  `0.0.0.0/00`;
- a mask of zeros: `10.0.0.0/0.0.0.0`;
- `any` and `anywhere`.

Any other match narrows the rule: `-i lo`, `-i eth+`, `--dport 22`,
`-m conntrack`, `-p icmp`, `!`. So does a dynamic argument
(`-s "$ip"`), as for the other values of a rule. Outside quotes it may split
into an option (see below). `-D`, `-C`, `-g` and `OUTPUT` are not read.

With a policy of DROP and no rule after it that drops,
`iptables -A INPUT -j ACCEPT` opens the machine. So it is risky, though it may
also stand after
other rules that drop.

**firewall-cmd.** These let everything in:

- a zone or policy whose target is set to `ACCEPT`, or to a dynamic target
  (`--set-target`);
- a source of anywhere, or a dynamic one (`--add-source`),
  added to the `trusted` zone or to a dynamic zone.

A source added to another zone, or to the default zone (no `--zone`), only
moves it between zones.

**nft.** These let everything in:

- `policy accept` (or a dynamic policy) in a chain whose
  hook is not `output` or `postrouting`, and whose type is not `nat` or
  `route`. Those do not filter. So
  `nft add chain ip nat prerouting '{ type nat hook prerouting priority -100; policy accept; }'`
  is safe.
- a rule added with `add`, `insert` or `replace rule [FAMILY] TABLE CHAIN`,
  to a chain named `input` or `forward` (in any case) or dynamic. Its
  statements must be `accept` and only these: `counter`, `log`, a
  `comment`, an address match of anywhere (`ip saddr 0.0.0.0/0`), and where
  it goes (`handle N`, `position N`, `index N`).

The hook and type are the chain's own. What a chain says ends with the
command it is in, or at the next `chain` word. A `;` inside its braces does
not end it. So a hook named for one chain does not carry over to another on
the line.

So `nft insert rule inet filter input accept` is risky, and
`nft add rule inet filter input tcp dport 22 accept` is safe. Any other
statement narrows
the rule, and so does a dynamic word. A rule written inside
a chain's braces in a table's definition is not read.

**ufw.** `allow` lets everything in, also after `insert N`, `prepend` or
`route`. It needs `from` or `to`, and nothing but these:

- `in`;
- a `from` and `to` of anywhere (`any`, or a mask that keeps none of the
  address, as for `iptables`), or dynamic;
- `proto` of every service, or dynamic;
- `log` and `comment`.

A port, an interface, an application or `out` narrows it: `ufw allow 22`,
`ufw allow from any to any port 22`.

### firewalld's direct interface

**firewalld's direct interface** hands iptables its arguments:

- `firewall-cmd --direct --passthrough FAMILY ARGS` (and
  `--add-passthrough`) is read as `iptables ARGS`, whatever the family
  (`ipv4`, `ipv6`, `eb`).
- `--direct --add-rule FAMILY TABLE CHAIN PRIORITY ARGS` is read as
  `iptables -t TABLE -I CHAIN ARGS`.

So `firewall-cmd --direct --passthrough ipv4 -F` is risky, and
`--passthrough ipv4 -L` is safe.

## Services the system runs

### Disabling a service

**Services the system runs.** These take a service out of what the system
runs:

- `systemctl disable` and `mask`, unless `--user` is the last of `--user`,
  `--system` and `--global`;
- `launchctl bootout`, `unload`, `remove` and `disable`.

The one thing read as the workspace's own is a plist inside the workspace.
So `launchctl unload ./x.plist` and `launchctl bootout gui/501 ./x.plist`
are safe. These are not:

- `bootout gui/501/com.x`, a label;
- `bootout system/…`;
- any plist in `/Library/LaunchDaemons` or `~/Library/LaunchAgents`.

A dynamic domain is a user's when what it starts with says
so: `gui/$UID`, `user/$(id -u)`. Otherwise (`$domain`) it may be `system`.

`launchctl config system|user KEY VALUE` sets what launchd starts services
with, for good. It is risky: `changes how the system starts services`.

`launchctl setenv NAME VALUE` and `launchctl unsetenv NAME` change what
launchd gives every process it starts for the user from then on. That
includes a `PATH` or a `DYLD_INSERT_LIBRARIES`. They are risky, with `sudo`
or without: `changes environment variables of the user's later sessions`.
With no operand they print a usage, and are safe. `launchctl getenv NAME`
and `launchctl export` only read.

`launchctl unload -D domain` unloads every plist in that search path
(`-D system`, `-D all`). So it is risky whatever the domain.

A dynamic command word (`systemctl $verb x`) is risky.

Some `systemctl` options take a value: `-t`, `--message`, `--capsule`,
`--what`, `--timestamp`, `--image`, `--legend` and the like, also
abbreviated. Their values do not count as the verb. They are not read as
`--user` or `--system` either. One walk of the arguments skips the values,
and finds those two. So `systemctl -p --user disable x` is a system-wide
disable. `timedatectl -p NTP set-ntp false` skips its `-p`/`--property`
value the same way.

The other init systems are read the same way. These take a service out of
what starts at boot, as `systemctl disable` does, whatever the service:

- `rc-update del`, or `delete`, or a dynamic verb;
- `update-rc.d name disable` or `remove`;
- `chkconfig name off`, or `chkconfig --del name` (`-d` on SUSE), with
  `--level` skipped.

`rc-update add`, `update-rc.d name defaults` or `enable`, and
`chkconfig name on`, are safe.

### systemctl verbs that change many units

- `isolate` starts a target, and stops every unit it does not want. So it is
  risky whatever the target. Without a target it is an error, and safe.
- `isolate` of some targets is also `stop_system`, as `systemctl poweroff`
  and `rescue` are. Those are `poweroff`, `reboot`, `halt`, `kexec`,
  `soft-reboot`, `rescue`, `emergency`, `shutdown`, `exit`, `final`. Their
  runlevel aliases count too: `runlevel0`, `runlevel1` and `runlevel6`.
- `set-default` changes what the computer boots into. It is risky to a
  target other than `graphical`, `multi-user`, or the runlevels that alias
  them (`runlevel2` to `runlevel5`), with or without `.target`. It is risky
  to a dynamic one too.
- `preset-all` enables and disables units by the preset files.
- `edit`, `revert` and `preset` change how a protection runs. That holds for
  a unit that protects the machine (below), a pattern, or a dynamic unit. Of
  any other unit (`systemctl edit nginx`) they are safe, as
  is `get-default`.

These follow `--user` as `disable` does. So `systemctl --user isolate x.target`
changes only the user's own session, and is safe.

## Stopping a service

### What a stop is

**Stopping a service.** `systemctl stop`, `systemctl kill` and `service … stop`
are safe. A `stop docker` is a common development step, and a `stop`
is not a change to what the system runs at boot. The `launchctl stop` and
`start`, `restart`, `enable` and `reload` are safe too. There are two exceptions:

- A unit or label that runs a process the system needs is `stop_system`, as
  stopping the process is: `systemctl stop systemd-logind`,
  `launchctl kill TERM system/com.apple.WindowServer`. See [Stopping processes
  by
  name](rules.md#stopping-processes-by-name).
- A unit that protects the machine is risky. Stopping it is the same as
  turning that protection off. These are the firewalls, `apparmor`,
  `auditd`, `fail2ban`, and the antivirus and endpoint daemons listed
  below.

`systemctl kill` sends SIGTERM by default, which ends the daemon as `stop`
does. `auditd` refuses `stop`, so `kill` is how it is stopped. So `kill` is
read through the same rule. `systemctl kill firewalld`, `kill -s KILL auditd`
and `kill 'fire*'` are risky, and `kill docker` is safe.

### Patterns of units

`systemctl` matches a unit name holding `*`, `?` or `[` against the loaded
units. So a pattern is tested against three groups:

- the units that protect the machine;
- the slices that hold every system service: `system.slice`, `-.slice`;
- the units the system needs.

A pattern that may match a protecting unit or such a slice is risky:
`systemctl stop 'firewall*'`, `'*'`, `'clamd@*'`, `'ufw.*'`, `'*.slice'`.
So is one given to any other service manager, which the shell expands
against the files: `sv down /etc/service/*`, `cd /etc/service && sv down *`.

A unit is matched without case by its name, its name with `.service`, and
the name before its instance. A `[…]` set counts as any one character. A
brace list the shell expands (`{ufw,nginx}`) counts as a `*`.

A pattern whose reading may differ from `fnmatch`'s may match any name:

- one with a `\`: `'u\fw*'`;
- a class in a set: `'[[:alpha:]]fw'`, `[[=u=]]`, `[[.u.]]`;
- a set whose first member is `]`: `'[]u]fw'`, `'[!]]fw'`.

A pattern is `stop_system` when it may match a unit the system needs
(`'systemd-logi*'`). It is `stop_system` too when it may match a unit the
sessions, the machines or systemd run in:

- `user.slice`, `user-1000.slice`, `user@1000.service`;
- `session-3.scope`, `init.scope`;
- a pattern that may match one, as `'user*'` and `'*.scope'`.

One that matches none (`systemctl stop 'docker*'`) is everyday work.
Stopping `system.slice` by its name `stops every system service`.

### Which actions stop or disable

An action stops the service when it is one of these:

- `stop`, or a BSD spelling of it: `onestop`, `forcestop`, `faststop`,
  `quietstop`;
- `force-stop`, `kill`;
- an action the firewall and `AppArmor` scripts take their protection down
  with: `flush` (`service netfilter-persistent flush`) and `teardown`
  (`service apparmor teardown`).

An action disables the service when it is FreeBSD's `disable` or `delete`.
That holds alone, or after a prefix `rc.subr` reads: `one`, `force`, `fast`,
`quiet`. So `service sshd onedisable` writes `sshd_enable="NO"` to
`rc.conf`, as `sysrc sshd_enable=NO` does. `delete` removes it, as `sysrc -x` does. So
either is `system_settings` whatever the service, as `systemctl disable` is.

For `service name action`, a dynamic action may be a stop
or a disable. So it is `system_settings`: `service nginx $action`,
`changes a system service only known when it runs`. It is also what a stop of
that
name is, so `service sshd $action` is `stop_system` too.

FreeBSD's `-j jail` and `-E var=value` take a value. So the name and the
action are the words after it: `service -j jail sshd onedisable`,
`service -jjail sshd onedisable`. A dynamic word before them may be
such an option, and the word after it its value. So the name and the action
may be the words after either: `service $opt sshd onedisable`.

### Init scripts and other service managers

Every other service manager is read as `service`, a disable included:
`invoke-rc.d nginx disable`, `/usr/local/etc/rc.d/nginx onedisable`.

A program run from an init script folder is the service of its name, with
its first operand as the action. The folders are `/etc/init.d`,
`/etc/rc.d/init.d`, `/etc/rc.d` and `/usr/local/etc/rc.d`. The program is
placed where it lands. So `cd /etc/init.d && ./ufw stop` is the same as
`/etc/init.d/ufw stop`.

So is the script a shell runs, with the operands after it being the
script's:

- `sh /etc/init.d/ufw stop`, `bash -x …`;
- `cd /etc/init.d && sh ufw stop`, since a shell reads a script named
  without a folder from the working folder.

So is the script the line sources: `. /etc/init.d/ufw stop`, `source …`. A
shell given `-c` runs a line, which is read as one.

`invoke-rc.d name action` and `rc-service name action` read the same.
`rc-service`'s `-e` and `-r` take a name. Two exceptions:

- `invoke-rc.d --query` only asks whether the action would be allowed;
- `rc-service -U` (`--user`) runs the user's own services, as `systemctl --user`
  does.

runit's `sv command service...` stops each service when the command is one
of these:

- `stop`, `shutdown`, `force-stop`, `force-shutdown`;
- a command that starts with the letters `sv` reads as down, exit or pause:
  `d`, `D`, `x`, `X`, `e`, `E`, `p`;
- a dynamic command.

A service given as a folder (`/etc/service/ufw`) is the last part. A folder
named from inside it (`.`, `..`, `./`, `sshd/.`) is placed where it lands,
from where the line is. The service is that folder's last part. So
`cd /etc/service/sshd && sv down .` is `sv down sshd`. From a dynamic folder
(`cd $dir && sv down .`), the service is dynamic too. The `s6-svc` of s6
names its folders the same way.

`/etc/init.d/nginx restart`, `rc-service docker stop` and `sv down nginx`
are safe. `/etc/init.d/ssh stop` and `sv down sshd` are `stop_system`.

### The units that protect the machine

| Kind | Units |
| --- | --- |
| Firewalls | `firewalld`, `ufw`, `nftables`, `iptables`, `ip6tables`, `netfilter-persistent`, and the BSDs' `pf` and `ipfw` |
| Mandatory access control and auditing | `apparmor`, `auditd`, `fail2ban` |
| Antivirus and endpoint daemons | `clamav-daemon`, `clamav-freshclam`, `clamav-clamd`, `clamd`, `freshclam`, `mdatp`, `falcon-sensor`, `sentinelone`, `osqueryd`, `wazuh-agent`, `ossec` |

A unit is compared without `.service`, and without its instance
(`clamd@scan`).

### Stopping a daemon's process

Stopping the daemon's process is the same. `killall` and `pkill` of a name
that is, or a pattern that matches, one of these is `system_settings`:

- `auditd`, `firewalld`, `clamd`, `freshclam`, `mdatp`, `wdavdaemon`;
- `falcon-sensor`, `falcond`, `osqueryd`, `wazuh-agentd`, `sentineld`,
  `ossec-agentd`;
- on a Mac, `socketfilterfw`, `syspolicyd`, `XProtect`, `XprotectService`,
  `endpointsecurityd`, `com.crowdstrike.falcon.Agent`, and Little Snitch's
  daemon and network extension.

So `pkill firewalld`, `killall auditd` and `pkill audit` are risky. So is
`pkill agent`, which matches `wazuh-agentd`.

`pkill -f` also searches the command lines these daemons usually run with:
`/usr/sbin/firewalld --nofork --nopid`. So a pattern that runs past a name
into its arguments (`pkill -f 'auditd '`) is risky too.

Three are left out:

- `ufw`, which loads the rules and exits;
- `apparmor`, which lives in the kernel;
- `fail2ban-server`. `pkill` searches each name for its pattern, and `pkill app`
  and `pkill server` are everyday work.

Each pattern is read once, for the processes the system needs and the ones
that protect it, since a line may give thousands.

`launchctl kill` and `stop` of a daemon that protects a Mac are a bootout of
it. Such a daemon is a label that is, or starts with and a dot, one of these, without
case:

- `com.apple.alf`, the application firewall;
- `com.apple.auditd`;
- `com.apple.syspolicyd`, Gatekeeper;
- `com.apple.xprotect`, `com.apple.xprotectframework`;
- `com.apple.endpointsecurity`;
- `com.crowdstrike`, `com.microsoft.wdav`, `com.sentinelone`;
- `at.obdev.littlesnitchd`.

Examples are `launchctl kill 9 system/com.apple.alf` and
`launchctl stop com.apple.XProtect.daemon.scan`.

A `kill` whose ids come from a substitution (`kill $(pidof auditd)`) is
`stop_unknown`, as every such `kill` is.

## Other service managers

**Other service managers.** The rest are read through the same two verbs.

- A stop is a stop of each service it names, judged by the names above. One
  that protects the machine is `system_settings`. One the system needs is
  `stop_system`. A dynamic one is `system_settings`. Any other
  is safe.
- Taking a service out of what starts at boot is `system_settings`, whatever
  the service, as `systemctl disable` is.

### OpenBSD's rcctl

- `rcctl stop` stops each daemon.
- `rcctl disable`, and `rcctl set daemon status off`, disable it.
- A dynamic command, variable or value of `set status` may be either.
- `start`, `restart`, `check`, `ls`, `get` and `enable` are safe. So is
  `rcctl set daemon flags NO`, which `rcctl` refuses.

### FreeBSD's sysrc

`sysrc` disables a service in these cases:

- it sets a `NAME_enable` to anything `rc.subr` does not read as on. On is
  `YES`, `TRUE`, `ON` or `1`, without case.
- it changes one with `+=` or `-=`;
- it removes one: `-x`, `-X`.

A dynamic word may be such an assignment, unless what is
known of it names another variable. A dynamic option may be
`-x`.

`sysrc -c` only checks. `sysrc -f FILE` of a file in the workspace is the
workspace's own. These are not:

- a file elsewhere, or a dynamic one;
- any file under `-R` or `-j`, where `sysrc` runs again in that root or jail
  and reads the file there.

### s6

s6's `s6-svc` stops each service folder under these options:

- `-d` or `-D`;
- `-p`, `-P` or `-s STOP`. A pause freezes it, as runit's `sv pause` does.
- a dynamic option.

`-u`, `-r`, `-l`, and the signals that end the process, are safe, since s6
starts it again. But `-O`, `-o` or `-Q` says not to start it again. Then a
signal that ends it (any but `CONT` and `WINCH`), or a restart, stops it:
`s6-svc -Ot`.

`s6-rc -d change` (or `-D`, or `stop`) stops each service.

- `-a` adds every service that is up: `stops every system service`.
- `-p` takes down every service it is not given, as `isolate` does.
- `-n` is a dry run.

### dinit

- `dinitctl stop` and `release` stop each service.
- `signal SIG service` is read as `systemctl kill`.
- `disable` disables it.
- `shutdown` is `stop_system`.

`-u` (`--user`) is the user's own instance. Some later arguments may name the
system's instance instead:

- a later `-s` (`--system`);
- a socket (`-p`, `--socket-path`), which `dinitctl` uses whatever `-u`
  says;
- a dynamic argument.

### insserv and the legacy update-rc.d

`insserv -r` takes a script out of the boot sequence, unless `-n` makes it a
dry run. That holds for `--remove` or a prefix of it, or a dynamic option.

The legacy `update-rc.d name stop NN runlevel... .` disables the service in
these cases:

- a stop group names a runlevel the system runs in: `2` to `5`, or `S`;
- a stop group names a dynamic one;
- it names none: `update-rc.d ssh stop`.

Stopping it in `0`, `1` and `6`, as the old default did, is safe.

### Runlevel folders

A script run from a runlevel folder is the init script its link names,
without the `S` or `K` and the number that order it. The folders are
`/etc/rc0.d` to `/etc/rc6.d`, `/etc/rcS.d`, and the same under `/etc/rc.d`.
So `/etc/rc2.d/K01ssh stop` is `stop_system`, as `/etc/init.d/ssh stop` is.
Renaming or linking one (`mv /etc/rc2.d/S01ssh /etc/rc2.d/K01ssh`) is
already a write to a system folder.

### Homebrew

Homebrew's `brew services stop` and `kill` (or a dynamic command) stop each
formula's service. Its `--all` stops every one it runs, any
of which may protect the machine.

- `brew services stop postgresql` is safe.
- `brew services stop fail2ban` and `brew services stop --all` are not.

A dynamic subcommand may be `services`, and what follows it
its command and formulas. So `brew $cmd services stop postgresql` (and any
`brew $cmd`) `changes a system service only known when it runs`.

### nsenter

`nsenter` is a wrapper. What it runs in the init process's namespaces is
judged. So `nsenter -t 1 -a systemctl stop sshd` is `stop_system` (see
[Wrappers and scripts](wrappers-and-scripts.md#wrappers-and-scripts)).

## Backups and machine-wide preferences

### Backups

**Backups.** These are risky: `tmutil delete`, `deletelocalsnapshots`,
`deleteinprogress`, `thinlocalsnapshots`, `disable`, `disablelocal` and
`removedestination`. `listbackups`, `status`, `startbackup` and `enable` are
safe.

### Machine-wide preferences

**Machine-wide preferences.** These are risky:

- `defaults delete <domain>` with no key, and `defaults import`. The reason
  says "deletes" for a delete with no key, and "replaces" for an import.
- any `defaults write`, `delete`, `import` or `rename` whose domain is a path
  in a system folder: `/Library/Preferences/…`;
- `pmset` with `-a`, `-b`, `-c` or `-u`. So is `pmset` with any first
  operand but the actions that only act or read: `sleepnow`,
  `displaysleepnow`, `touch`, `noidle`, `boot`. The flag is optional in
  `pmset sleep 0`, and the operand is then a setting. `-g` reads.
- `networksetup` and `systemsetup` options that start `-set`, `-add`,
  `-remove`, `-create`, `-delete`, `-rename`, `-duplicate`, `-order`,
  `-import`;
- `scutil --set`;
- `hostnamectl set-…` and `timedatectl set-…`;
- the verbs `hostnamectl` has since systemd 249, when given a value:
  `hostname`, `icon-name`, `chassis`, `deployment`, `location`. So
  `hostnamectl hostname newname` is risky. With no value they print.
- `hostname name` and `hostname -F`.

A key that keeps a protection on is not an application's own.
`LSQuarantine` of `com.apple.LaunchServices` (or its file) has Gatekeeper
check what is downloaded. Writing, deleting or renaming it is risky:
`changes the quarantine of downloaded files`. So is a dynamic key there.

These are safe:

- an application's own keys: `defaults write com.example.app key value`,
  `defaults delete com.apple.dock persistent-apps`;
- a path in the user's own folder;
- `defaults read`, `pmset -g`, and the `-get`/`-list` options.

A domain given as a path in the workspace is a file of the workspace's own,
whatever the verb: `defaults delete ./Info.plist`,
`defaults import ./Info.plist x.plist`.

### These programs in each shell

- `sv` is read in POSIX shells only. In PowerShell it is `Set-Variable`.
- pwsh on Linux and macOS runs the native `hostname` and `service`. So they
  are read in PowerShell as in POSIX: `hostname newname` and `service ufw stop`
  are risky there too.
- In cmd, `hostname` is Windows' own, which sets nothing, and there is no
  `service`.
- An init script is read in PowerShell too: `& '/etc/init.d/ufw' stop`,
  `Start-Process /etc/init.d/ufw stop`. On Linux, pwsh runs a path under
  `/etc/init.d` as the script it is. The cmd shell never does.

### Arguments that may be options

An argument of any of these programs may be dynamic, and may
be an option (see [Dynamic values](unknown-values.md#dynamic-values)). Then it may be the
option that changes a setting. So a line in which the program's own reading
finds nothing is `system_settings` all the same: "may change a machine
setting with an option only known when it runs". Examples are
`iptables -A INPUT -s $ip -j DROP`, `iptables -L $chain` and
`networksetup -getinfo $service`.

The program's own reading may take such an argument as a possible option.
Then its finding says what that option may do instead:

- `iptables $flag` and `iptables "-$F"` "may change the firewall with an
  option only known when it runs";
- `spctl $x` "may change Gatekeeper …".

Quoted with nothing before it, such an argument is one word, a value. So
`iptables -A INPUT -s "$ip" -j DROP` is safe.

`service`, `launchctl` and the other service managers take no option that
changes what their words do. Their own reading judges each word, an unknown
one included. So `service $name status` is safe. `service nginx $action` is
the stop or disable it may be.

## Environment variables of later sessions

A variable the user's later sessions start with is a setting of the machine,
in all but name. `PATH` or `DYLD_INSERT_LIBRARIES` changes what every program
they run next is.

`setx` writes one to the user's registry, `HKCU\Environment`, as
`reg add HKCU\Environment` does. So any `setx` with an operand, or an option but
its
help, is `system_settings`, for every name:
`changes environment variables of the user's later sessions`. Examples are
`setx PATH C:\evil`, `setx FOO bar`, `setx /F x.txt` and `setx /K HKCU\x PATH`.
That holds in cmd, in
PowerShell, and in a POSIX line, where Git Bash runs `setx.exe`. With `/M`
or `-m`, in any case, it is `changes environment variables for every user`.

Help is `setx` alone, or a line whose every argument is a help switch. The
switches are `/?` and `-?`, and `//?` in a POSIX line, Git Bash's escape for
`/?`. Help prints, and stays safe. `setx PATH x /?` is not help, and is
risky.

`launchctl setenv` and `unsetenv` are the same on macOS
([above](#machine-settings-on-macos-and-linux)).

In PowerShell, any call of `[Environment]::SetEnvironmentVariable` is read
as the .NET change it is: `calls .NET to change environment variables`. That
holds whatever the name, the value, and the target (`User`, `Machine` or
`Process`). `Set-ItemProperty HKCU:\Environment` is read as a change of the
registry.
