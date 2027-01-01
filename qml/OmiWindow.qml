import QtQuick
import QtQuick.Window
import "../examples/qml"

Window {
    id: root
    visible: true
    opacity: (peeking || entered) && place.visible !== false ? 1 : 0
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
        visible: false,
        reaction: "",
        reaction_seq: 0,
        bouncing: false
    })
    property real bounceX: 40
    property real bounceY: 40
    property real bounceDx: 3
    property real bounceDy: 2
    property real pop: 0
    property int seenReaction: 0
    property int placeSeq: 0
    property string endpoint: ""
    property string runtimeDir: ""
    property bool entranceStarted: false
    property bool peeking: false
    property bool entered: false
    // The kit peek lasts one 4.5 s cycle. The short wait before it lets the empty desktop be seen.
    readonly property int peekDelayMs: 700
    readonly property int peekCycleMs: 4500

    function showIfReady() {
        const xhr = new XMLHttpRequest()
        xhr.onreadystatechange = function () {
            if (xhr.readyState !== XMLHttpRequest.DONE)
                return
            if (xhr.responseText && xhr.responseText.trim() === "1") {
                root.place = Object.assign({}, root.place, { visible: true })
                root.beginEntrance()
            } else {
                readyRetry.restart()
            }
        }
        xhr.open("GET", "file://" + root.runtimeDir + "/speakers-ready")
        xhr.send()
    }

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

    function faceMode() {
        if (root.peeking)
            return "peek"
        const mode = root.place.mode || "idle"
        // The kit has no speaking face. Speech keeps the calm idle face.
        if (mode === "speaking")
            return "idle"
        return mode
    }

    function beginEntrance() {
        if (root.entered || root.peeking || peekDelay.running)
            return
        root.entranceStarted = true
        peekDelay.start()
    }

    function showPeek() {
        if (root.place.visible === false)
            return
        root.peeking = true
        root.visible = true
        root.opacity = 1
        root.pop = 1
        peekCycle.start()
    }

    function finishEntrance() {
        root.peeking = false
        root.entered = true
        root.pop = 1
    }

    function applyPlace(next) {
        // Store the sequence before anything that can fail. The next request
        // waits for a newer place only after this sequence is kept.
        if (next.seq)
            root.placeSeq = next.seq
        const wasVisible = root.place.visible !== false && root.visible
        root.place = next
        if (next.visible !== false) {
            if (!root.entered && !root.peeking) {
                root.beginEntrance()
            } else if (root.entered) {
                root.visible = true
                root.opacity = 1
                if (!wasVisible) {
                    root.pop = 0
                    popIn.start()
                } else {
                    root.pop = 1
                }
            }
        } else if (wasVisible || root.peeking) {
            peekDelay.stop()
            peekCycle.stop()
            root.peeking = false
            popOut.start()
        }
        if (next.w)
            root.width = next.w + (next.bouncing ? 36 : 0)
        if (next.h)
            root.height = next.h + (next.bouncing ? 36 : 0)
        if (next.reaction && next.reaction_seq && next.reaction_seq !== root.seenReaction) {
            root.seenReaction = next.reaction_seq
            omi.react(next.reaction)
        }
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
            const faceW = root.place.w || 108
            const faceH = root.place.h || 108
            root.bounceX += root.bounceDx
            root.bounceY += root.bounceDy
            if (root.bounceX < 0 || root.bounceX + faceW > root.width) root.bounceDx *= -1
            if (root.bounceY < 0 || root.bounceY + faceH > root.height) root.bounceDy *= -1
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
                // A bad place must not be asked for again until the place changes.
                const header = xhr.getResponseHeader("X-Olu-Seq")
                if (header === null || header === "")
                    return
                root.placeSeq = Number(header)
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
        root.showIfReady()
        root.readEndpoint()
    }

    Timer {
        id: peekDelay
        interval: root.peekDelayMs
        repeat: false
        onTriggered: root.showPeek()
    }

    Timer {
        id: peekCycle
        interval: root.peekCycleMs
        repeat: false
        onTriggered: root.finishEntrance()
    }

    Timer {
        id: readyRetry
        interval: 200
        repeat: false
        onTriggered: root.showIfReady()
    }

    Timer {
        id: placeRetry
        interval: 400
        repeat: false
        onTriggered: root.readPlace()
    }

    NumberAnimation {
        id: popIn
        target: root
        property: "pop"
        from: 0
        to: 1
        duration: 280
        easing.type: Easing.OutBack
        onFinished: root.pop = 1
    }

    NumberAnimation {
        id: popOut
        target: root
        property: "pop"
        to: 0
        duration: 180
        easing.type: Easing.InCubic
        onFinished: root.visible = false
    }

    Omi {
        id: omi
        scale: 0.72 + 0.28 * root.pop
        opacity: root.pop
        width: root.place.w || 108
        height: root.place.h || 108
        x: root.place.bouncing ? root.bounceX : 0
        y: root.place.bouncing ? root.bounceY : 0
        color: root.place.color || "#d6b779"
        mode: root.faceMode()
    }
}
