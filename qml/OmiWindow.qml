import QtQuick
import QtQuick.Window
import "../examples/qml"

Window {
    id: root
    visible: place.visible !== false
    title: "olu-omi"
    color: "transparent"
    flags: Qt.FramelessWindowHint | Qt.WindowDoesNotAcceptFocus
    width: place.w || 300
    height: place.h || 300

    property var place: ({
        x: 490,
        y: 210,
        w: 300,
        h: 300,
        mode: "idle",
        color: "#d6b779",
        visible: true,
        reaction: "",
        reaction_seq: 0
    })
    property int seenReaction: 0

    function readPlace() {
        const xhr = new XMLHttpRequest()
        xhr.onreadystatechange = function () {
            if (xhr.readyState !== XMLHttpRequest.DONE || !xhr.responseText)
                return
            try {
                const next = JSON.parse(xhr.responseText)
                root.place = next
                if (next.w)
                    root.width = next.w
                if (next.h)
                    root.height = next.h
                root.visible = next.visible !== false
                if (next.reaction && next.reaction_seq && next.reaction_seq !== root.seenReaction) {
                    root.seenReaction = next.reaction_seq
                    omi.react(next.reaction)
                }
            } catch (err) {
            }
        }
        xhr.open("GET", "file:///run/user/1000/olu/omi-place.json?" + Date.now())
        xhr.send()
    }

    Timer {
        interval: 16
        running: true
        repeat: true
        onTriggered: root.readPlace()
    }

    Omi {
        id: omi
        anchors.fill: parent
        color: root.place.color || "#d6b779"
        mode: root.place.mode || "idle"
    }
}
