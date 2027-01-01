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
        reaction_seq: 0,
        bouncing: false
    })
    property real bounceX: 40
    property real bounceY: 40
    property real bounceDx: 3
    property real bounceDy: 2
    property int seenReaction: 0
    property int placeSeq: 0
    property string endpoint: ""
    property string runtimeDir: ""

    function readEndpoint() {
        const xhr = new XMLHttpRequest()
        xhr.onreadystatechange = function () {
            if (xhr.readyState !== XMLHttpRequest.DONE)
                return
            if (xhr.responseText) {
                root.endpoint = xhr.responseText.trim()
                root.readPlace()
            } else {
                placeRetry.restart()
            }
        }
        xhr.open("GET", "file://" + root.runtimeDir + "/endpoint")
        xhr.send()
    }

    function applyPlace(next) {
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
        if (next.seq)
            root.placeSeq = next.seq
        if (next.bouncing && !root.bounce.running) {
            root.bounceX = next.x || 40
            root.bounceY = next.y || 40
        }
    }

    Timer {
        id: bounce
        interval: 16
        running: root.place.bouncing === true
        repeat: true
        onTriggered: {
            root.bounceX += root.bounceDx
            root.bounceY += root.bounceDy
            const screenW = Screen.width
            const screenH = Screen.height
            if (root.bounceX < 0 || root.bounceX + root.width > screenW) root.bounceDx *= -1
            if (root.bounceY < 0 || root.bounceY + root.height > screenH) root.bounceDy *= -1
            if (!root.endpoint) return
            const xhr = new XMLHttpRequest()
            xhr.open("POST", root.endpoint + "/omi-place")
            xhr.send(JSON.stringify({
                x: Math.round(root.bounceX),
                y: Math.round(root.bounceY),
                w: Math.round(root.width),
                h: Math.round(root.height),
                mode: root.place.mode,
                color: root.place.color,
                visible: true,
                reaction: root.place.reaction,
                reaction_seq: root.place.reaction_seq,
                bouncing: true
            }))
        }
    }

    function readPlace() {
        if (!root.endpoint) {
            root.readEndpoint()
            return
        }
        const xhr = new XMLHttpRequest()
        xhr.onreadystatechange = function () {
            if (xhr.readyState !== XMLHttpRequest.DONE)
                return
            if (xhr.status !== 200) {
                placeRetry.restart()
                return
            }
            try {
                root.applyPlace(JSON.parse(xhr.responseText))
            } catch (err) {
            }
            root.readPlace()
        }
        xhr.open("GET", root.endpoint + "/omi-place?after=" + root.placeSeq)
        xhr.send()
    }

    Component.onCompleted: {
        const args = Qt.application.arguments
        for (let i = 0; i < args.length; i++) {
            const value = String(args[i])
            if (value.indexOf("/olu") >= 0 && !value.endsWith(".qml"))
                root.runtimeDir = value
        }
        root.readEndpoint()
    }

    Timer {
        id: placeRetry
        interval: 400
        repeat: false
        onTriggered: root.readPlace()
    }

    Omi {
        id: omi
        anchors.fill: parent
        color: root.place.color || "#d6b779"
        mode: root.place.mode || "idle"
    }
}
