#!/bin/sh
# VelocityMind is supervised directly by runit via /etc/sv/velocitymind.
# This core-service script only prepares runtime state directories so runsv
# never races against an unmonitored Stage 1 background process.
mkdir -p /var/lib/velocitymind /run/velocitymind
chmod 0750 /var/lib/velocitymind
chmod 0755 /run/velocitymind
