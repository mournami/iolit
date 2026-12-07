# Native packages

`sh scripts/package_linux_native.sh` converts the full checked Linux development
archive into DEB and RPM packages using fpm. It does not run the archive installer.
The package owns `/usr/lib/iolit`, `/usr/bin/iolitctl`, `/usr/bin/iolit-gui`, the
systemd unit, sysusers/module configuration, desktop entry and icon.

The manual `/opt/iolit` installation must first be removed with its own
`install.sh --uninstall` without `--purge`. Its settings remain in
`/var/lib/iolit`. Do not remove the manual installation until a package is ready.

After installation:

```
sudo usermod -aG iolit "$USER"
sudo systemctl enable --now iolit
```

Log in again, then launch `iolit-gui` as a normal user. Packages do not enable the
service automatically. Package removal stops the service and retains data and
the group. Updates restart an active service.

CI builds both formats and installs/removes DEB on Ubuntu 24.04. RPM metadata is
checked, but installation on Fedora still needs native acceptance testing.
The GUI build baseline is Ubuntu 24.04; older glibc systems are not promised.
