import QtQuick
import QtQuick.Window
import QtQuick.Effects
import QtMultimedia

Window {
    id: root
    visible: true
    title: spec.title || "olu-asset"
    color: "transparent"
    flags: Qt.FramelessWindowHint | Qt.WindowDoesNotAcceptFocus
    width: 640
    height: 360

    property var spec: ({})
    property string specPath: ""
    property real fade: 0
    property string shownImage: ""
    property bool leaving: false
    property string motion: "none"

    readonly property int shadowShiftX: 10
    readonly property int shadowShiftY: 6
    readonly property real shadowBlur: 1.0
    readonly property real shadowOpacity: 0.38
    readonly property int shadowBlurMax: 48
    readonly property string shadowTint: "#0b100f"
    readonly property int padLeft: 32
    readonly property int padTop: 32
    readonly property int padRight: 68
    readonly property int padBottom: 60
    readonly property bool videoKind: spec.kind === "video"
    readonly property bool plateKind: spec.kind === "shadow"
    readonly property bool mediaKind: spec.media === true || !!(spec.image) || videoKind || plateKind
    readonly property bool documentKind: !!(spec.text) && !videoKind && !plateKind && !(spec.shape)
    readonly property bool splitDocument: documentKind && !!(spec.image)
    readonly property bool imageOnRight: spec.image_side === "right"

    property int specSeq: 0
    property string endpoint: ""
    property string specName: ""
    property string runtimeDir: ""

    function readEndpoint() {
        const xhr = new XMLHttpRequest()
        xhr.onreadystatechange = function () {
            if (xhr.readyState !== XMLHttpRequest.DONE)
                return
            if (xhr.responseText) {
                root.endpoint = xhr.responseText.trim()
                root.readSpec()
            } else {
                specRetry.restart()
            }
        }
        xhr.open("GET", "file://" + root.runtimeDir + "/endpoint")
        xhr.send()
    }

    function readSpec() {
        if (!specPath)
            return
        if (!root.endpoint) {
            root.readEndpoint()
            return
        }
        const xhr = new XMLHttpRequest()
        xhr.onreadystatechange = function () {
            if (xhr.readyState !== XMLHttpRequest.DONE)
                return
            if (xhr.status !== 200 || !xhr.responseText) {
                specRetry.restart()
                return
            }
            try {
                const next = JSON.parse(xhr.responseText)
                if (next.seq !== undefined && next.seq !== null)
                    root.specSeq = next.seq
                root.applySpec(next)
            } catch (err) {
                // A bad spec must not be asked for again until the asset changes.
                const header = xhr.getResponseHeader("X-Olu-Seq")
                if (header === null || header === "")
                    return
                root.specSeq = Number(header)
            }
            root.readSpec()
        }
        xhr.open("GET", root.endpoint + "/asset?name=" + root.specName + "&after=" + root.specSeq)
        xhr.send()
    }

    function markFade(kind) {
        if (!root.endpoint || !root.specName)
            return
        const xhr = new XMLHttpRequest()
        xhr.open("POST", root.endpoint + "/fade-done")
        xhr.send(root.specName + " " + kind)
    }

    function applySpec(next) {
        const previous = root.shownImage
        root.spec = next
        if (next.width)
            root.width = next.width
        if (next.height)
            root.height = next.height
        if (next.title)
            root.title = next.title
        root.motion = next.motion || "none"
        if (next.image && next.image !== previous && previous) {
            root.shownImage = next.image
            fadeOut.restart()
        } else if (next.image) {
            root.shownImage = next.image
        }
        if (next.fade === "out") {
            root.leaving = true
            fadeIn.stop()
            fadeOutToGone.restart()
        } else if (!root.leaving && root.fade < 0.99 && !fadeIn.running)
            fadeIn.restart()
        if (root.videoKind) {
            clip.muted = next.muted === true
            if (next.video_state === "playing")
                clip.play()
            else if (next.video_state === "paused")
                clip.pause()
            else if (next.video_state === "stopped")
                clip.stop()
            if (next.command === "skip")
                clip.seek(clip.position + 10000)
        }
    }

    Component.onCompleted: {
        // The talk desktop writes the asset spec before this window opens.
        const args = Qt.application.arguments
        for (let i = 0; i < args.length; i++) {
            const value = String(args[i])
            if (value.indexOf("/olu") >= 0 && !value.endsWith(".json") && !value.endsWith(".qml"))
                root.runtimeDir = value
            if (value.endsWith(".json")) {
                root.specPath = value
                const slash = value.lastIndexOf("/")
                const file = slash >= 0 ? value.substring(slash + 1) : value
                root.specName = file.replace(".json", "")
            }
        }
        root.readEndpoint()
        fadeIn.start()
    }

    onEndpointChanged: {
        if (root.endpoint && root.fade > 0.99)
            root.markFade("in")
    }

    Timer {
        id: specRetry
        interval: 400
        repeat: false
        onTriggered: root.readSpec()
    }

    NumberAnimation {
        id: fadeIn
        target: root
        property: "fade"
        from: 0
        to: 1
        duration: 420
        easing.type: Easing.OutCubic
        onFinished: root.markFade("in")
    }

    SequentialAnimation {
        id: fadeOut
        NumberAnimation { target: root; property: "fade"; to: 0.15; duration: 180 }
        ScriptAction { script: picture.source = root.shownImage ? ("file://" + root.shownImage) : "" }
        NumberAnimation { target: root; property: "fade"; to: 1; duration: 220 }
    }

    SequentialAnimation {
        id: fadeOutToGone
        NumberAnimation { target: root; property: "fade"; to: 0; duration: 360; easing.type: Easing.InCubic }
        ScriptAction { script: root.markFade("out") }
        ScriptAction { script: Qt.quit() }
    }

    Item {
        id: stage
        anchors.fill: parent
        opacity: root.fade
        transform: [
            Translate { id: drift; x: 0; y: 0 },
            Scale { id: pulse; origin.x: stage.width / 2; origin.y: stage.height / 2; xScale: 1; yScale: 1 },
            Rotation { id: spin; origin.x: stage.width / 2; origin.y: stage.height / 2; angle: 0 }
        ]

        SequentialAnimation {
            running: root.motion === "drift"
            loops: Animation.Infinite
            NumberAnimation { target: drift; property: "x"; from: 0; to: 18; duration: 1600; easing.type: Easing.InOutQuad }
            NumberAnimation { target: drift; property: "x"; from: 18; to: 0; duration: 1600; easing.type: Easing.InOutQuad }
        }
        SequentialAnimation {
            running: root.motion === "rise"
            loops: Animation.Infinite
            NumberAnimation { target: drift; property: "y"; from: 0; to: -16; duration: 1400; easing.type: Easing.InOutQuad }
            NumberAnimation { target: drift; property: "y"; from: -16; to: 0; duration: 1400; easing.type: Easing.InOutQuad }
        }
        SequentialAnimation {
            running: root.motion === "pulse"
            loops: Animation.Infinite
            NumberAnimation { target: pulse; property: "xScale"; from: 1; to: 1.18; duration: 700; easing.type: Easing.InOutQuad }
            NumberAnimation { target: pulse; property: "xScale"; from: 1.18; to: 1; duration: 700; easing.type: Easing.InOutQuad }
        }
        SequentialAnimation {
            running: root.motion === "pulse"
            loops: Animation.Infinite
            NumberAnimation { target: pulse; property: "yScale"; from: 1; to: 1.18; duration: 700; easing.type: Easing.InOutQuad }
            NumberAnimation { target: pulse; property: "yScale"; from: 1.18; to: 1; duration: 700; easing.type: Easing.InOutQuad }
        }
        NumberAnimation {
            running: root.motion === "spin"
            loops: Animation.Infinite
            target: spin
            property: "angle"
            from: 0
            to: 360
            duration: 4800
        }

        Rectangle {
            id: plate
            visible: root.plateKind
            x: root.padLeft
            y: root.padTop
            width: Math.max(1, parent.width - root.padLeft - root.padRight)
            height: Math.max(1, parent.height - root.padTop - root.padBottom)
            color: "#01000000"
        }

        Rectangle {
            id: page
            visible: root.documentKind
            anchors.fill: parent
            anchors.margins: 10
            color: root.spec.panel || "#202927"
        }

        Rectangle {
            id: photoPlate
            visible: picture.visible && !root.splitDocument
            x: picture.x + (picture.width - picture.paintedWidth) / 2
            y: picture.y + (picture.height - picture.paintedHeight) / 2
            width: picture.paintedWidth > 0 ? picture.paintedWidth : picture.width
            height: picture.paintedHeight > 0 ? picture.paintedHeight : picture.height
            color: "#ff131918"
        }

        Image {
            id: picture
            visible: !!(root.spec.image) && !root.videoKind && !root.plateKind
            x: root.splitDocument ? (root.imageOnRight ? parent.width * 0.52 : 28) : root.padLeft
            y: root.splitDocument ? 28 : root.padTop
            width: root.splitDocument ? Math.max(1, parent.width * 0.42) : Math.max(1, parent.width - root.padLeft - root.padRight)
            height: root.splitDocument ? Math.max(1, parent.height - 56) : Math.max(1, parent.height - root.padTop - root.padBottom)
            fillMode: Image.PreserveAspectFit
            smooth: true
            mipmap: true
            asynchronous: false
            source: root.shownImage ? ("file://" + root.shownImage) : (root.spec.image ? ("file://" + root.spec.image) : "")
        }

        Video {
            id: clip
            visible: root.videoKind
            x: 0
            y: 0
            width: parent.width
            height: parent.height
            source: root.videoKind && root.spec.path ? ("file://" + root.spec.path) : ""
            muted: root.spec.muted === true
            fillMode: VideoOutput.PreserveAspectFit
            loops: MediaPlayer.Infinite
            onVisibleChanged: if (visible && root.spec.video_state === "playing") play()
        }

        Text {
            visible: root.documentKind
            x: root.splitDocument ? (root.imageOnRight ? 32 : parent.width * 0.50) : 32
            y: 24
            width: root.splitDocument ? Math.max(1, parent.width * 0.44) : Math.max(1, parent.width - 64)
            height: Math.max(1, parent.height - 48)
            wrapMode: Text.WordWrap
            clip: true
            color: root.spec.foreground || "#ddd6bf"
            font.family: root.spec.font || "DejaVu Sans Mono"
            font.pixelSize: root.splitDocument || (root.spec.text || "").length > 280 ? 18 : ((root.spec.text || "").length > 80 ? 20 : Math.max(20, Math.min(Math.round(parent.height * 0.22), 32)))
            lineHeight: 1.25
            text: root.spec.text || ""
        }

        Canvas {
            id: mark
            visible: !!(root.spec.shape) && root.spec.shape !== "line" && !(root.spec.image)
            anchors.fill: parent
            onPaint: {
                const ctx = getContext("2d")
                ctx.reset()
                ctx.clearRect(0, 0, width, height)
                ctx.fillStyle = root.spec.accent || "#d6b779"
                ctx.strokeStyle = root.spec.accent || "#d6b779"
                ctx.lineWidth = 3
                const shape = root.spec.shape
                const r = Math.min(width, height) * 0.28
                const cx = width / 2
                const cy = height / 2
                if (shape === "circle" || shape === "sun" || shape === "moon") {
                    ctx.beginPath()
                    ctx.arc(cx, cy, r, 0, Math.PI * 2)
                    ctx.fill()
                } else {
                    ctx.strokeRect(root.padLeft, root.padTop, width - root.padLeft - root.padRight, height - root.padTop - root.padBottom)
                }
            }
            onVisibleChanged: if (visible) requestPaint()
        }

        Rectangle {
            visible: root.spec.shape === "line"
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width
            height: 2
            color: root.spec.accent || "#d6b779"
        }

        MultiEffect {
            visible: root.mediaKind && !root.videoKind
            source: root.plateKind ? plate : (root.spec.image ? picture : mark)
            anchors.fill: parent
            shadowEnabled: true
            shadowBlur: root.shadowBlur
            shadowOpacity: root.shadowOpacity
            shadowHorizontalOffset: root.shadowShiftX
            shadowVerticalOffset: root.shadowShiftY
            shadowColor: root.shadowTint
            blurMax: root.shadowBlurMax
            autoPaddingEnabled: false
        }
    }
}
