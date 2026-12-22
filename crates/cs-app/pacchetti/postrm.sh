#!/bin/sh
# Dopo la disinstallazione: il tipo «pacchetto Scrivistorie» e l'app che lo apre.
command -v update-mime-database >/dev/null 2>&1 && update-mime-database /usr/share/mime || true
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q /usr/share/applications || true
exit 0
