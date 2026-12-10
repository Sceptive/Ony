# SPDX-License-Identifier: GPL-2.0-or-later
# Ony: the Phase 1 GUI suite (plan, "Tests: OculiX"). Run with scripts/gui-tests.sh.
*** Settings ***
Library           OnyLibrary.py
Test Teardown     Stop Ony

*** Variables ***
${PASSPHRASE}     gui-Suite-Passphrase-9k2m

*** Test Cases ***
An mRemoteNG file asks to be protected, and stays read-only when not
    Start Ony    seed-2.6.xml
    Wait For Text    Protect this file with a new random password?
    Click Text    Keep read-only
    Wait For Text    Read-only: this file uses mRemoteNG's built-in password.
    Wait For Text    host-a
    Ony Should Still Run
    Stop Ony
    File Should Not Have Changed    seed-2.6.xml

A new file starts from a random master password
    ${path}=    Start Ony    new-confCons.xml
    Wait For Text    New configuration file
    Wait For Text    Another random password
    Click Text    Create
    Wait For Text    Search connections
    File Should Exist    ${path}

An SSH connection with a key, its passphrase asked, and the terminal working
    ${port}    ${key}    ${user}=    Start Test Sshd    ${PASSPHRASE}
    Start Ony    new-confCons.xml
    Click Text    Create
    # The arrow beside New connection (an icon) lists the protocols; the editor opens.
    Click Image    new-connection-type.png
    Click Text    SSH2
    Wait For Text    Apply and close
    Type Into Field After    Name    gui-ssh
    Type Into Field After    Host    127.0.0.1
    Type Into Field After    Port    ${port}
    Type Into Field After    Username    ${user}
    # The sign-in picker shows its value, Automatic, until Key file is chosen.
    Click Text    Automatic
    Click Text    Key file
    Type Into Field After    Key file    ${key}
    Click Text    Apply and close
    Double Click Text    gui-ssh
    # The passphrase dialog, inside the tab.
    Wait For Text    asks:
    Type Text    ${PASSPHRASE}
    Press Return
    Type Text    echo ony-$((6*7))\n
    Screen Text Should Contain    ony-42

Quick Connect signs in with its key
    ${port}    ${key}    ${user}=    Start Test Sshd    ${PASSPHRASE}
    Start Ony    new-confCons.xml    onyQuickConnectSSHAuth=key    onyQuickConnectIdentityFile=${key}    quickConnectProtocol=SSH2
    Click Text    Create
    Click Text    Quick connect: host[:port]
    Type Text    ${user}@127.0.0.1:${port}
    Press Return
    Wait For Text    asks:
    Type Text    ${PASSPHRASE}
    Press Return
    Type Text    echo quick-$((6*7))\n
    Screen Text Should Contain    quick-42

Switching the language changes the interface at once
    Start Ony    new-confCons.xml
    Click Text    Create
    Press Shortcut    ,    cmd
    Wait For Text    Interface language
    Click Text    System default
    Click Text    Română
    Wait For Text    Limba interfetei
