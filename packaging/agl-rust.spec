Name:           agl-rust
Version:        %{agl_version}
Release:        1%{?dist}
Summary:        Linux launcher for Arizona RP and Rodina
License:        LicenseRef-Unspecified AND Apache-2.0 AND OFL-1.1
URL:            https://github.com/GADGETN1K/agl-rust
Source0:        agl-rust
Source1:        io.github.gadgetn1k.ArizonaLinuxLauncher.desktop
Source2:        README.md
Source3:        CHANGELOG.md
Source4:        Roboto-LICENSE
Source5:        Roboto-NOTICE
Source6:        io.github.gadgetn1k.ArizonaLinuxLauncher.png
Source7:        Fira-OFL.txt
ExclusiveArch:  x86_64
Requires:       gtk4 >= 4.8
Requires:       python3 >= 3.11
Requires:       bash
Requires:       fontconfig

%global debug_package %{nil}

%description
Unofficial native GTK launcher for Arizona RP and Rodina on Linux.
Windows game clients run through Wine or Proton via umu.

%prep

%build

%install
install -Dm755 %{SOURCE0} %{buildroot}%{_bindir}/agl-rust
install -Dm644 %{SOURCE1} %{buildroot}%{_datadir}/applications/io.github.gadgetn1k.ArizonaLinuxLauncher.desktop
install -Dm644 %{SOURCE6} %{buildroot}%{_datadir}/icons/hicolor/256x256/apps/io.github.gadgetn1k.ArizonaLinuxLauncher.png
install -Dm644 %{SOURCE2} %{buildroot}%{_docdir}/agl-rust/README.md
install -Dm644 %{SOURCE3} %{buildroot}%{_docdir}/agl-rust/CHANGELOG.md

install -Dm644 %{SOURCE4} %{buildroot}%{_licensedir}/agl-rust/Roboto-LICENSE
install -Dm644 %{SOURCE5} %{buildroot}%{_licensedir}/agl-rust/Roboto-NOTICE
install -Dm644 %{SOURCE7} %{buildroot}%{_licensedir}/agl-rust/Fira-OFL.txt

%files
%{_bindir}/agl-rust
%{_datadir}/applications/io.github.gadgetn1k.ArizonaLinuxLauncher.desktop
%{_datadir}/icons/hicolor/256x256/apps/io.github.gadgetn1k.ArizonaLinuxLauncher.png
%doc %dir %{_docdir}/agl-rust
%doc %{_docdir}/agl-rust/README.md
%doc %{_docdir}/agl-rust/CHANGELOG.md
%license %{_licensedir}/agl-rust/Roboto-LICENSE
%license %{_licensedir}/agl-rust/Roboto-NOTICE
%license %{_licensedir}/agl-rust/Fira-OFL.txt
