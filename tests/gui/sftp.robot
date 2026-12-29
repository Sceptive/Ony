# SPDX-License-Identifier: GPL-2.0-or-later
# Ony: the file manager's GUI suite (README.md, "File manager: SFTP and SMB in two panes"). Run with scripts/gui-tests.sh.
*** Settings ***
Library           OnyLibrary.py
Test Teardown     Stop Ony

*** Keywords ***
Open The File Manager On Alpha
    Start Ony With Two Servers
    Wait For Text    Protect this file with a new random password?
    Click Text    Keep read-only
    Right Click Text    alpha
    Click Text    Transfer files (SFTP)
    # Of the folder on the server: ssh has logged on.
    Wait For Text    report.txt

*** Test Cases ***
Files are downloaded and uploaded from the keyboard
    Put File    alpha/report.txt    from alpha
    Put File    here/photo.txt    from here
    Open The File Manager On Alpha
    # Letters go to the name that starts with them.
    Type Text    report
    Press Function Key    5
    Wait For Text    to This computer
    Press Return
    File Should Become    here/report.txt    from alpha
    Go To Pane    right
    Type Text    photo
    Press Function Key    5
    Wait For Text    to alpha
    Press Return
    File Should Become    alpha/photo.txt    from here

A file that is already there is asked about
    Put File    alpha/report.txt    from alpha
    Put File    here/report.txt    older
    Open The File Manager On Alpha
    Type Text    report
    Press Function Key    5
    Wait For Text    to This computer
    Press Return
    Wait For Text    is already there
    File Should Become    here/report.txt    older
    Click Text    Replace
    File Should Become    here/report.txt    from alpha

Closing the tab during a copy asks first
    Put File    alpha/report.txt    from alpha
    Put File    here/report.txt    older
    Open The File Manager On Alpha
    Type Text    report
    Press Function Key    5
    Wait For Text    to This computer
    Press Return
    Wait For Text    is already there
    Click Text    10 Close
    Wait For Text    Stop the work under way?
    Click Text    Stop it
    Text Should Not Be Shown    report.txt
    File Should Become    here/report.txt    older
    Ony Should Still Run

Files go from one server to another
    Put File    alpha/report.txt    from alpha
    Put File    alpha/moved.txt    moved
    Put File    bravo/inside.txt    in bravo
    Open The File Manager On Alpha
    # The right pane's header lists the places it can show.
    Click Text    This computer
    Click Text    Lab / bravo
    Wait For Text    inside.txt
    Go To Pane    left
    Type Text    report
    Press Function Key    5
    Wait For Text    to bravo
    Press Return
    File Should Become    bravo/report.txt    from alpha
    Type Text    moved
    Press Function Key    6
    Wait For Text    to bravo
    Press Return
    File Should Become    bravo/moved.txt    moved
    File Should Be Gone    alpha/moved.txt

A row is dragged into a folder of the other pane
    Put File    alpha/report.txt    from alpha
    Put File    here/inbox/kept.txt    kept
    Open The File Manager On Alpha
    Drag Text    report.txt    inbox
    File Should Become    here/inbox/report.txt    from alpha
    File Should Become    alpha/report.txt    from alpha
