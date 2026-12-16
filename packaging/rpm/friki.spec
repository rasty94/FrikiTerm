# RPM del CLI `friki` (Rocky Linux/RHEL 9 y 10). Empaqueta lo ya compilado por
# `cargo build --release`: rpmbuild -bb --define "_version X.Y.Z" --define "_srcroot $PWD"
# Requires de bibliotecas (glibc, libdbus-1) los calcula rpmbuild solo.
Name:           friki
Version:        %{_version}
Release:        1%{?dist}
Summary:        Cliente SSH, Telnet, serie y de transferencia de ficheros para terminal
License:        MIT OR Apache-2.0
URL:            https://github.com/rasty94/FrikiTerm

%description
Cliente SSH y de terminal con sesiones TOML, known_hosts compatible con OpenSSH
y llavero del sistema.

# El binario ya viene sin símbolos de depuración del perfil release.
%global debug_package %{nil}

%install
cd %{_srcroot}
install -Dpm755 target/release/friki %{buildroot}%{_bindir}/friki
install -Dpm644 README.md %{buildroot}%{_docdir}/friki/README.md
install -Dpm644 crates/friki-cli/assets/gen/friki.1 %{buildroot}%{_mandir}/man1/friki.1
c=crates/friki-cli/assets/gen/completions
install -Dpm644 $c/friki.bash %{buildroot}%{_datadir}/bash-completion/completions/friki
install -Dpm644 $c/_friki %{buildroot}%{_datadir}/zsh/site-functions/_friki
install -Dpm644 $c/friki.fish %{buildroot}%{_datadir}/fish/vendor_completions.d/friki.fish

%files
%{_bindir}/friki
%{_docdir}/friki/README.md
%{_mandir}/man1/friki.1*
%{_datadir}/bash-completion/completions/friki
%{_datadir}/zsh/site-functions/_friki
%{_datadir}/fish/vendor_completions.d/friki.fish
