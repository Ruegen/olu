import QtQuick
import QtQuick.Window
import "../examples/qml"

Window {
    id: root
    width: 1280
    height: 720
    visible: true
    title: state.name || "Olu"
    color: state.background || "#131918"
    visibility: Window.FullScreen

    property var state: ({
        name: "Olu",
        mode: "idle",
        text: "",
        reaction: "",
        voice_down: false,
        bouncing: false,
        password: false,
        mic_live: false,
        mic_missing: true,
        mic_level: 0,
        background: "#131918",
        panel: "#202927",
        accent: "#d6b779",
        foreground: "#ddd6bf"
    })
    property string endpoint: ""
    property bool passwordOpen: false
    property bool passwordVisible: false
    property string panelColor: "#202927"
    property string accentColor: "#d6b779"
    property string foregroundColor: "#ddd6bf"
    property string fieldColor: "#131918"
    property string lineText: ""
    property string talkMode: "idle"
    property bool bouncing: false
    property bool micLive: false
    property bool micMissing: true
    property real micLevel: 0
    property bool replyShown: false
    property real replyOpacity: 0

    function readEndpoint() {
        const xhr = new XMLHttpRequest();
        xhr.onreadystatechange = function () {
            if (xhr.readyState !== XMLHttpRequest.DONE) return;
            if (xhr.responseText) root.endpoint = xhr.responseText.trim();
        };
        const runtime = "file://" + (Qt.platform.os === "linux" ? "" : "") ;
        xhr.open("GET", endpointUrl);
        xhr.send();
    }

    property string endpointUrl: ""

    Component.onCompleted: {
        // The desktop writes the local address before the window opens.
        root.endpointUrl = "file:///run/user/1000/olu/endpoint";
        root.readEndpoint();
    }

    function pull() {
        if (!root.endpoint) {
            root.readEndpoint();
            return;
        }
        const xhr = new XMLHttpRequest();
        xhr.onreadystatechange = function () {
            if (xhr.readyState !== XMLHttpRequest.DONE || xhr.status !== 200) return;
            root.state = JSON.parse(xhr.responseText);
            root.color = root.state.background;
            root.panelColor = root.state.panel || "#202927";
            root.accentColor = root.state.accent || "#d6b779";
            root.foregroundColor = root.state.foreground || "#ddd6bf";
            root.fieldColor = root.state.background || "#131918";
            root.lineText = root.state.text || "";
            root.talkMode = root.state.mode || "idle";
            root.bouncing = root.state.bouncing === true;
            root.micLive = root.state.mic_live === true;
            root.micMissing = root.state.mic_missing === true;
            root.micLevel = root.state.mic_level || 0;
            if (root.state.reaction) omi.react(root.state.reaction);
            const open = root.state.password === true;
            root.passwordVisible = open;
            if (open && !root.passwordOpen) {
                root.requestActivate();
                passwordField.forceActiveFocus();
            }
            if (!open) passwordField.text = "";
            root.passwordOpen = open;
        };
        xhr.open("GET", root.endpoint + "/state");
        xhr.send();
    }

    Timer {
        interval: 40
        running: true
        repeat: true
        onTriggered: root.pull()
    }

    Omi {
        id: omi
        width: 280
        height: 280
        x: root.bouncing ? bounce.x : (root.width - width) / 2 + (root.lineText ? -220 : 0)
        y: root.bouncing ? bounce.y : (root.height - height) / 2
        color: root.accentColor
        mode: root.talkMode
        Behavior on anchors.horizontalCenterOffset {
            NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
        }
    }

    onLineTextChanged: {
        if (root.lineText.length === 0) {
            root.replyShown = false;
            root.replyOpacity = 0;
            return;
        }
        root.replyShown = true;
        root.replyOpacity = 0;
        fadeKick.restart();
    }

    Timer {
        id: fadeKick
        interval: 16
        repeat: false
        onTriggered: root.replyOpacity = 1
    }

    Text {
        id: replyText
        visible: opacity > 0
        opacity: root.replyOpacity
        anchors.verticalCenter: parent.verticalCenter
        anchors.left: omi.right
        anchors.leftMargin: 28
        width: Math.min(420, root.width * 0.36)
        wrapMode: Text.WordWrap
        color: root.foregroundColor
        font.pixelSize: 28
        text: root.lineText
        Behavior on opacity {
            NumberAnimation { duration: 420; easing.type: Easing.OutCubic }
        }
    }

    // Copy of the top-left desktop switch icons. The real bar stays behind fullscreen.
    Row {
        id: desktopSwitch
        z: 20
        x: 34
        y: 3
        spacing: 1
        height: 20

        Repeater {
            model: 6
            Item {
                required property int index
                readonly property int slot: index + 1
                width: 20
                height: 20

                Text {
                    visible: slot !== 6
                    anchors.centerIn: parent
                    text: String(slot)
                    color: root.foregroundColor
                    opacity: 0.45
                    font.pixelSize: 13
                }

                Item {
                    visible: slot === 6
                    anchors.centerIn: parent
                    width: 16
                    height: 16
                    Repeater {
                        model: [
                            [0, 0, 300, 20], [0, 20, 20, 260], [280, 20, 20, 260],
                            [0, 280, 160, 20], [180, 280, 120, 20], [140, 20, 20, 20],
                            [40, 40, 120, 20], [220, 40, 40, 20], [40, 60, 20, 180],
                            [240, 60, 20, 180], [40, 240, 220, 20], [20, 140, 20, 20],
                            [140, 260, 20, 20], [100, 110, 20, 40], [180, 110, 20, 40]
                        ]
                        Rectangle {
                            required property var modelData
                            x: modelData[0] * 16 / 300
                            y: modelData[1] * 16 / 300
                            width: Math.max(1, modelData[2] * 16 / 300)
                            height: Math.max(1, modelData[3] * 16 / 300)
                            color: root.accentColor
                        }
                    }
                }

                MouseArea {
                    anchors.fill: parent
                    onClicked: root.switchDesktop(slot)
                }
            }
        }
    }

    function switchDesktop(slot) {
        if (!root.endpoint) return
        const xhr = new XMLHttpRequest()
        xhr.open("POST", root.endpoint + "/workspace")
        xhr.send(String(slot))
    }

    Item {
        id: micBadge
        visible: root.micLive || root.micMissing
        opacity: root.micMissing ? 0.35 : 1
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.margins: 28
        width: 92
        height: 44
        Accessible.role: Accessible.Graphic
        Accessible.name: root.micMissing ? "Microphone unplugged" : "Microphone in use"

        Item {
            id: micWaves
            visible: root.micLive
            anchors.left: parent.left
            anchors.verticalCenter: parent.verticalCenter
            width: 40
            height: 28

            Repeater {
                model: 4
                Rectangle {
                    required property int index
                    width: 4
                    height: 6 + root.micLevel * (10 + index * 4)
                    color: root.accentColor
                    anchors.bottom: parent.bottom
                    x: index * 9
                    Behavior on height {
                        NumberAnimation { duration: 80; easing.type: Easing.OutCubic }
                    }
                }
            }
        }

        Rectangle {
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            width: 44
            height: 44
            color: "transparent"
            border.width: 2
            border.color: root.accentColor
            opacity: micPulse.level
        }

        Rectangle {
            width: 10
            height: 16
            radius: 0
            anchors.horizontalCenter: parent.right
            anchors.horizontalCenterOffset: -22
            anchors.top: parent.top
            anchors.topMargin: 8
            color: root.accentColor
        }

        Rectangle {
            width: 16
            height: 2
            anchors.horizontalCenter: parent.right
            anchors.horizontalCenterOffset: -22
            anchors.bottom: parent.bottom
            anchors.bottomMargin: 10
            color: root.accentColor
        }

        Rectangle {
            width: 2
            height: 8
            anchors.horizontalCenter: parent.right
            anchors.horizontalCenterOffset: -22
            anchors.bottom: parent.bottom
            anchors.bottomMargin: 10
            color: root.accentColor
        }

        Rectangle {
            visible: root.micMissing
            width: 28
            height: 2
            color: root.foregroundColor
            anchors.right: parent.right
            anchors.rightMargin: 8
            anchors.verticalCenter: parent.verticalCenter
            rotation: -45
        }

        QtObject {
            id: micPulse
            property real level: 1
        }

        SequentialAnimation {
            running: root.micLive
            loops: Animation.Infinite
            NumberAnimation {
                target: micPulse
                property: "level"
                from: 1
                to: 0.35
                duration: 700
                easing.type: Easing.InOutQuad
            }
            NumberAnimation {
                target: micPulse
                property: "level"
                from: 0.35
                to: 1
                duration: 700
                easing.type: Easing.InOutQuad
            }
        }
    }

    QtObject {
        id: bounce
        property real x: 40
        property real y: 40
        property real dx: 3
        property real dy: 2
    }

    Timer {
        interval: 16
        running: root.bouncing
        repeat: true
        onTriggered: {
            bounce.x += bounce.dx;
            bounce.y += bounce.dy;
            if (bounce.x < 0 || bounce.x + omi.width > root.width) bounce.dx *= -1;
            if (bounce.y < 0 || bounce.y + omi.height > root.height) bounce.dy *= -1;
        }
    }

    Rectangle {
        id: passwordShadow
        visible: root.passwordVisible
        anchors.centerIn: parent
        anchors.horizontalCenterOffset: 3
        anchors.verticalCenterOffset: 4
        width: 420
        height: 120
        color: "#000000"
        opacity: 0.4
        z: 10
    }

    Rectangle {
        id: passwordBox
        objectName: "passwordBox"
        visible: root.passwordVisible
        anchors.centerIn: parent
        width: 420
        height: 120
        color: root.panelColor
        border.width: 1
        border.color: root.accentColor
        z: 11

        Text {
            id: passwordLabel
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.margins: 14
            color: root.foregroundColor
            font.pixelSize: 16
            text: "Type the sudo password"
        }

        Rectangle {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            anchors.margins: 14
            anchors.top: passwordLabel.bottom
            anchors.topMargin: 8
            color: root.fieldColor
            border.width: passwordField.activeFocus ? 2 : 1
            border.color: root.accentColor

            TextInput {
                id: passwordField
                objectName: "passwordField"
                anchors.fill: parent
                anchors.margins: 10
                color: root.foregroundColor
                font.pixelSize: 22
                echoMode: TextInput.Password
                clip: true
                focus: passwordBox.visible
                selectByMouse: true
                Keys.onReturnPressed: root.submitPassword()
                Keys.onEnterPressed: root.submitPassword()
                Keys.onEscapePressed: root.cancelPassword()
            }
        }
    }

    function submitPassword() {
        if (!root.endpoint || passwordField.text.length === 0) return
        const xhr = new XMLHttpRequest()
        xhr.open("POST", root.endpoint + "/password")
        xhr.send(passwordField.text)
        passwordField.text = ""
    }

    function cancelPassword() {
        passwordField.text = ""
        if (!root.endpoint) return
        const xhr = new XMLHttpRequest()
        xhr.open("POST", root.endpoint + "/hear")
        xhr.send("clear")
    }

    Shortcut {
        sequence: "Esc"
        enabled: !root.passwordVisible
        onActivated: Qt.quit()
    }

    Shortcut {
        sequence: "q"
        enabled: !root.passwordVisible
        onActivated: Qt.quit()
    }
}
