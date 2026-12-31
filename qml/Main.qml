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
        background: "#131918",
        accent: "#d6b779",
        foreground: "#ddd6bf"
    })
    property string endpoint: ""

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
            if (root.state.reaction) omi.react(root.state.reaction);
        };
        xhr.open("GET", root.endpoint + "/state");
        xhr.send();
    }

    Timer {
        interval: 120
        running: true
        repeat: true
        onTriggered: root.pull()
    }

    Omi {
        id: omi
        width: 280
        height: 280
        anchors.centerIn: parent
        anchors.horizontalCenterOffset: state.text ? -220 : 0
        color: state.accent || "#d6b779"
        mode: state.mode || "idle"
        Behavior on anchors.horizontalCenterOffset {
            NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
        }
    }

    Text {
        visible: state.text !== undefined && state.text.length > 0
        anchors.verticalCenter: parent.verticalCenter
        anchors.left: omi.right
        anchors.leftMargin: 28
        width: Math.min(420, root.width * 0.36)
        wrapMode: Text.WordWrap
        color: state.foreground || "#ddd6bf"
        font.pixelSize: 28
        text: state.text || ""
    }

    Shortcut {
        sequence: "Esc"
        onActivated: Qt.quit()
    }

    Shortcut {
        sequence: "q"
        onActivated: Qt.quit()
    }
}
