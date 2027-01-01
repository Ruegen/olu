import QtQuick
import QtQuick.Window
import "../examples/qml"

Window {
    id: root
    visible: place.visible !== false
    title: "olu-omi"
    color: "transparent"
    flags: Qt.FramelessWindowHint | Qt.WindowDoesNotAcceptFocus | Qt.WindowTransparentForInput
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
        root.visible = next.visible !== false
        if (next.bouncing) {
            root.width = next.screen_w || Screen.width
            root.height = next.screen_h || Screen.height
        } else {
            if (next.w)
                root.width = next.w
            if (next.h)
                root.height = next.h
        }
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
            const face = root.place.w || 108
            root.bounceX += root.bounceDx
            root.bounceY += root.bounceDy
            if (root.bounceX < 0 || root.bounceX + face > root.width) root.bounceDx *= -1
            if (root.bounceY < 0 || root.bounceY + face > root.height) root.bounceDy *= -1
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
        width: root.place.w || 108
        height: root.place.h || 108
        x: root.place.bouncing ? root.bounceX : 0
        y: root.place.bouncing ? root.bounceY : 0
        color: root.place.color || "#d6b779"
        mode: root.place.mode || "idle"
    }
}
