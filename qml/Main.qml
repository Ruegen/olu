import QtQuick
import QtQuick.Window
import QtQuick.Effects
import QtMultimedia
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
        foreground: "#ddd6bf",
        font: "DejaVu Sans Mono"
    })
    property string systemFont: "DejaVu Sans Mono"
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
    property string pendingLine: ""
    property string leavingLine: ""
    property string runtimeDir: ""
    property int lastSlot: 6
    property string micFile: runtimeDir ? ("file://" + runtimeDir + "/mic-level") : ""
    property var articles: []
    property var scene: []
    property string videoPath: ""
    property string videoFrame: ""
    property int videoFrameSeq: 0
    property string videoState: ""
    property bool videoFullscreen: false
    readonly property bool assetFullscreen: root.videoFullscreen
    property int videoCommandSeq: 0
    property bool articleMode: false
    readonly property bool youtubeVideo: root.videoPath.indexOf("https://www.youtube.com/embed/") === 0
    // The play area is the open screen. Grok chooses each place inside it.
    readonly property real playLeft: 0.04
    readonly property real playRight: 0.96
    readonly property real playTop: 0.14
    readonly property real playBottom: 0.92
    readonly property int oluGap: 20
    // Light comes from the left, so the shadow falls right and a little down.
    // Soft elevation: modest offset, wide blur, low opacity, darker tint of the desktop.
    readonly property int shadowShiftX: 10
    readonly property int shadowShiftY: 6
    readonly property real shadowBlur: 1.0
    readonly property real shadowOpacity: 0.38
    readonly property int shadowBlurMax: 48
    readonly property string shadowTint: "#0b100f"
    readonly property int shadowPadLeft: 32
    readonly property int shadowPadTop: 32
    readonly property int shadowPadRight: 68
    readonly property int shadowPadBottom: 60

    function fitPiece(px, py, pw, ph) {
        const left = Math.round(root.width * root.playLeft);
        const right = Math.round(root.width * root.playRight) - root.shadowPadRight;
        const top = Math.round(root.height * root.playTop);
        const bottom = Math.round(root.height * root.playBottom) - root.shadowPadBottom;
        let w = Math.max(1, Math.min(Math.round(pw), right - left));
        let h = Math.max(1, Math.min(Math.round(ph), bottom - top));
        let x = Math.max(left, Math.min(Math.round(px), right - w));
        let y = Math.max(top, Math.min(Math.round(py), bottom - h));
        if (root.articleMode) {
            const ol = omi.x - root.oluGap;
            const ot = omi.y - root.oluGap - root.shadowPadBottom;
            const oright = omi.x + omi.width + root.oluGap;
            const overlap = x < oright && x + w + root.shadowPadRight > ol && y + h + root.shadowPadBottom > ot && y < omi.y + omi.height + root.oluGap;
            if (overlap && y < ot && ot - y >= 24)
                h = Math.max(1, Math.min(h, ot - y));
            if (x < oright && x + w + root.shadowPadRight > ol && y + h + root.shadowPadBottom > ot) {
                x = Math.max(x, Math.round(oright));
                w = Math.max(1, right - x);
            }
        }
        if (x + w > right)
            w = Math.max(1, right - x);
        if (y + h > bottom)
            h = Math.max(1, bottom - y);
        return { x: x, y: y, w: w, h: h };
    }

    function fitAspect(maxX, maxY, maxW, maxH, aspect) {
        let w = Math.max(1, maxW);
        let h = w / aspect;
        if (h > maxH) {
            h = Math.max(1, maxH);
            w = h * aspect;
        }
        return {
            x: Math.round(maxX),
            y: Math.round(maxY),
            w: Math.round(w),
            h: Math.round(h)
        };
    }

    function fitVideo() {
        if (root.videoFullscreen) {
            return { x: 0, y: 0, w: root.width, h: root.height };
        }
        // Fill the open desktop. Keep the top marks, Olu, and the shadow clear.
        const edge = 4;
        const top = 26;
        const right = root.width - edge - root.shadowPadRight;
        const screenBottom = root.height - edge - root.shadowPadBottom;
        const oluRight = omi.x + omi.width + root.oluGap;
        const oluTop = omi.y - root.oluGap;
        const above = {
            x: edge,
            y: top,
            w: Math.max(1, right - edge),
            h: Math.max(1, oluTop - top)
        };
        const beside = {
            x: Math.round(oluRight),
            y: top,
            w: Math.max(1, right - oluRight),
            h: Math.max(1, screenBottom - top)
        };
        return (beside.w * beside.h >= above.w * above.h) ? beside : above;
    }

    function pieceIsMedia(item) {
        if (!item)
            return false;
        if (item.media === true || !!(item.image))
            return true;
        const kind = String(item.kind || "").toLowerCase();
        return ["image", "video", "diagram", "graph", "chart", "svg", "media", "picture", "photo", "illustration"].indexOf(kind) >= 0;
    }

    component LiftShadow: MultiEffect {
        required property Item liftSource
        source: liftSource
        anchors.fill: liftSource
        visible: liftSource.opacity > 0 || liftSource.visible
        shadowEnabled: true
        shadowBlur: root.shadowBlur
        shadowOpacity: root.shadowOpacity
        shadowHorizontalOffset: root.shadowShiftX
        shadowVerticalOffset: root.shadowShiftY
        shadowColor: root.shadowTint
        blurMax: root.shadowBlurMax
        autoPaddingEnabled: false
        paddingRect: Qt.rect(-root.shadowPadLeft, -root.shadowPadTop, root.shadowPadLeft + root.shadowPadRight, root.shadowPadTop + root.shadowPadBottom)
    }

    function readEndpoint() {
        const xhr = new XMLHttpRequest();
        xhr.onreadystatechange = function () {
            if (xhr.readyState !== XMLHttpRequest.DONE) return;
            if (xhr.responseText) {
                root.endpoint = xhr.responseText.trim();
                root.pull();
                root.pullMic();
            } else {
                stateRetry.restart();
            }
        };
        const runtime = "file://" + (Qt.platform.os === "linux" ? "" : "") ;
        xhr.open("GET", endpointUrl);
        xhr.send();
    }

    property string endpointUrl: ""

    Component.onCompleted: {
        // The desktop writes the local address before the window opens.
        const args = Qt.application.arguments
        for (let i = 0; i < args.length; i++) {
            const value = String(args[i])
            if (value.indexOf("/olu") >= 0 && value.indexOf("endpoint") < 0 && !value.endsWith(".qml"))
                root.runtimeDir = value
        }
        root.endpointUrl = root.runtimeDir ? ("file://" + root.runtimeDir + "/endpoint") : ""
        root.readEndpoint();
    }

    property int stateSeq: 0

    function pull() {
        if (!root.endpoint) {
            root.readEndpoint();
            stateRetry.restart();
            return;
        }
        const xhr = new XMLHttpRequest();
        xhr.onreadystatechange = function () {
            if (xhr.readyState !== XMLHttpRequest.DONE) return;
            if (xhr.status !== 200) {
                stateRetry.restart();
                return;
            }
            root.state = JSON.parse(xhr.responseText);
            root.color = root.state.background;
            root.panelColor = root.state.panel || "#202927";
            root.accentColor = root.state.accent || "#d6b779";
            root.foregroundColor = root.state.foreground || "#ddd6bf";
            root.systemFont = root.state.font || root.systemFont;
            root.fieldColor = root.state.background || "#131918";
            root.articles = root.state.articles || [];
            root.scene = root.state.scene || [];
            root.videoPath = root.state.video || "";
            root.videoFrame = root.state.video_frame || "";
            root.videoFrameSeq = root.state.video_frame_seq || 0;
            root.videoState = root.state.video_state || "";
            root.videoFullscreen = root.state.video_fullscreen === true;
            const seq = root.state.video_command_seq || 0;
            if (seq !== root.videoCommandSeq)
                root.videoCommandSeq = seq;
            root.articleMode = root.articles.length > 0 || root.scene.length > 0 || root.videoPath.length > 0;
            // Articles use their own cards. The spoken line stays empty while they are up.
            root.lineText = root.articleMode ? "" : (root.state.text || "");
            root.talkMode = root.state.mode || "listening";
            // The kit has no speaking face. Speech uses the calm idle face so
            // thinking eyes dropping is the visible start of the reply.
            omi.mode = root.talkMode === "speaking" ? "idle" : root.talkMode;
            root.bouncing = root.state.bouncing === true;
            if (!root.micFromFile) {
                root.micLive = root.state.mic_live === true;
                root.micMissing = root.state.mic_missing === true;
                root.micLevel = root.state.mic_level || 0;
            }
            if (root.state.seq)
                root.stateSeq = root.state.seq;
            if (root.state.last_slot)
                root.lastSlot = root.state.last_slot;
            if (root.state.reaction) {
                omi.react(root.state.reaction);
                root.omiReaction = root.state.reaction;
                root.omiReactionSeq += 1;
            }
            const open = root.state.password === true;
            root.passwordVisible = open;
            if (open && !root.passwordOpen) {
                root.requestActivate();
                passwordField.forceActiveFocus();
            }
            if (!open) passwordField.text = "";
            root.passwordOpen = open;
            root.pull();
        };
        xhr.open("GET", root.endpoint + "/state?after=" + root.stateSeq);
        xhr.send();
    }

    Timer {
        id: stateRetry
        interval: 400
        repeat: false
        onTriggered: root.pull()
    }

    property bool micFromFile: false

    property int micSeq: 0

    function pullMic() {
        if (!root.endpoint)
            return
        const xhr = new XMLHttpRequest();
        xhr.onreadystatechange = function () {
            if (xhr.readyState !== XMLHttpRequest.DONE) return;
            if (xhr.status !== 200) {
                micRetry.restart();
                return;
            }
            try {
                const next = JSON.parse(xhr.responseText);
                root.micFromFile = true;
                root.micLive = next.live === true;
                root.micMissing = !root.micLive;
                root.micLevel = Number(next.level) || 0;
                if (next.seq)
                    root.micSeq = next.seq;
            } catch (err) {
            }
            root.pullMic();
        };
        xhr.open("GET", root.endpoint + "/mic?after=" + root.micSeq);
        xhr.send();
    }

    Timer {
        id: micRetry
        interval: 400
        repeat: false
        onTriggered: root.pullMic()
    }

    Timer {
        interval: 1
        running: true
        repeat: false
        onTriggered: root.pull()
    }


    property int omiReactionSeq: 0
    property string omiReaction: ""

    function pushOmiPlace() {
        if (!root.endpoint)
            return
        const xhr = new XMLHttpRequest()
        xhr.open("POST", root.endpoint + "/omi-place")
        xhr.send(JSON.stringify({
            x: Math.round(omi.x),
            y: Math.round(omi.y),
            w: Math.round(omi.width),
            h: Math.round(omi.height),
            mode: omi.mode,
            color: String(root.accentColor),
            visible: !root.assetFullscreen,
            reaction: root.omiReaction,
            reaction_seq: root.omiReactionSeq,
            bouncing: root.bouncing,
            screen_w: root.width,
            screen_h: root.height
        }))
    }

    onArticleModeChanged: root.pushOmiPlace()
    Connections {
        target: omi
        function onXChanged() { if (!root.bouncing) root.pushOmiPlace() }
        function onYChanged() { if (!root.bouncing) root.pushOmiPlace() }
        function onWidthChanged() { root.pushOmiPlace() }
        function onHeightChanged() { root.pushOmiPlace() }
        function onModeChanged() { root.pushOmiPlace() }
    }
    onOmiReactionSeqChanged: root.pushOmiPlace()
    onAccentColorChanged: root.pushOmiPlace()
    onVideoFullscreenChanged: root.pushOmiPlace()

    Omi {
        id: omi
        // The visible Omi is its own window, kept above the floating assets.
        opacity: 0
        visible: false
        width: root.articleMode ? 108 : 300
        height: root.articleMode ? 108 : 300
        x: root.bouncing ? bounce.x : (root.articleMode ? 42 : (root.width - width) / 2 + (root.lineText ? -220 : 0))
        y: root.bouncing ? bounce.y : (root.articleMode ? root.height - height - 42 : (root.height - height) / 2)
        Behavior on width { NumberAnimation { duration: 220; easing.type: Easing.OutCubic } }
        Behavior on height { NumberAnimation { duration: 220; easing.type: Easing.OutCubic } }
        Behavior on x { NumberAnimation { duration: 220; easing.type: Easing.OutCubic } }
        Behavior on y { NumberAnimation { duration: 220; easing.type: Easing.OutCubic } }
        color: root.accentColor
        mode: root.talkMode === "speaking" ? "idle" : root.talkMode
        Behavior on anchors.horizontalCenterOffset {
            NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
        }
    }

    property string shownLine: ""

    onLineTextChanged: root.beginLineFade()

    function beginLineFade() {
        // Stay fully visible. When the next line arrives, the old line fades out
        // while the new line fades in.
        if (root.lineText === root.shownLine && !fadeOut.running && !fadeIn.running)
            return;
        if ((fadeOut.running || fadeIn.running) && root.pendingLine === root.lineText)
            return;
        root.pendingLine = root.lineText;
        fadeIn.stop();
        fadeOut.stop();
        if (root.shownLine.length > 0 && replyText.opacity > 0.05) {
            root.leavingLine = root.shownLine;
            leavingText.opacity = replyText.opacity;
            root.shownLine = root.pendingLine;
            replyText.opacity = 0;
            fadeOut.restart();
            if (root.shownLine.length > 0)
                fadeIn.restart();
        } else if (root.pendingLine.length > 0) {
            root.leavingLine = "";
            leavingText.opacity = 0;
            root.shownLine = root.pendingLine;
            replyText.opacity = 0;
            fadeIn.restart();
        } else {
            root.leavingLine = "";
            leavingText.opacity = 0;
            root.shownLine = "";
            replyText.opacity = 0;
        }
    }

    NumberAnimation {
        id: fadeOut
        target: leavingText
        property: "opacity"
        to: 0
        duration: 900
        easing.type: Easing.Linear
        onFinished: {
            root.leavingLine = "";
            leavingText.opacity = 0;
        }
    }

    NumberAnimation {
        id: fadeIn
        target: replyText
        property: "opacity"
        from: 0
        to: 1
        duration: 900
        easing.type: Easing.Linear
    }

    Text {
        id: leavingText
        visible: root.leavingLine.length > 0 || opacity > 0
        opacity: 0
        x: (root.state.place_width || 0) > 0 ? Math.round((root.state.place_x || 0) * root.width) : omi.x + omi.width + 28
        y: (root.state.place_width || 0) > 0 ? Math.round((root.state.place_y || 0) * root.height) : (root.height - height) / 2
        width: (root.state.place_width || 0) > 0 ? Math.round(root.state.place_width * root.width) : Math.min(420, root.width * 0.36)
        wrapMode: Text.WordWrap
        color: root.foregroundColor
        font.family: root.systemFont
        font.pixelSize: 28
        text: root.leavingLine
    }

    Text {
        id: replyText
        visible: root.shownLine.length > 0 || opacity > 0
        opacity: 0
        x: (root.state.place_width || 0) > 0 ? Math.round((root.state.place_x || 0) * root.width) : omi.x + omi.width + 28
        y: (root.state.place_width || 0) > 0 ? Math.round((root.state.place_y || 0) * root.height) : (root.height - height) / 2
        width: (root.state.place_width || 0) > 0 ? Math.round(root.state.place_width * root.width) : Math.min(420, root.width * 0.36)
        wrapMode: Text.WordWrap
        color: root.foregroundColor
        font.family: root.systemFont
        font.pixelSize: 28
        text: root.shownLine
    }

    // Video plays in its own mpv window. The talk window does not copy frames.

    Repeater {
        model: root.articles
        delegate: Item {
            id: articleItem
            required property int index
            required property var modelData
            readonly property bool hasImage: !!(modelData.image)
            readonly property bool imageRight: modelData.image_side === "right"
            readonly property int imageWidth: Math.round(Math.min(Math.round((modelData.width || 0.42) * root.width) * 0.58, root.width * 0.42))
            readonly property int imageHeight: Math.round(articleItem.imageWidth * 0.68)
            readonly property int imageGap: Math.round(root.width * 0.012)
            readonly property real contentHeight: Math.max(hasImage ? imageHeight : 0, lineColumn.implicitHeight)
            readonly property var fitted: root.assetFullscreen && index === 0
                ? { x: 0, y: 0, w: root.width, h: root.height }
                : root.fitPiece(
                    (modelData.x || 0) * root.width,
                    (modelData.y || 0) * root.height,
                    (modelData.width || 0.30) * root.width,
                    contentHeight
                )
            width: fitted.w
            height: root.assetFullscreen && index === 0 ? fitted.h : Math.min(contentHeight, fitted.h)
            x: fitted.x
            y: fitted.y
            visible: false
            clip: false
            opacity: 0
            Behavior on opacity { NumberAnimation { duration: 450; easing.type: Easing.Linear } }

            FontMetrics {
                id: articleMetrics
                font.family: root.systemFont
                font.pixelSize: Math.max(22, Math.round(root.height / 20))
            }

            Image {
                id: articleImage
                visible: articleItem.hasImage
                opacity: 0
                width: articleItem.imageWidth
                height: articleItem.imageHeight
                anchors.left: articleItem.imageRight ? undefined : parent.left
                anchors.right: articleItem.imageRight ? parent.right : undefined
                anchors.top: parent.top
                fillMode: Image.PreserveAspectFit
                smooth: true
                mipmap: true
                asynchronous: false
                source: articleItem.hasImage ? ("file://" + articleItem.modelData.image) : ""
            }

            LiftShadow {
                visible: articleItem.hasImage
                liftSource: articleImage
            }

            Column {
                id: lineColumn
                width: parent.width
                spacing: 2
                Repeater {
                    model: articleItem.wrappedLines(articleItem.modelData.text || "")
                    Text {
                        required property var modelData
                        width: lineColumn.width
                        leftPadding: modelData.beside && !articleItem.imageRight ? (articleItem.imageWidth + articleItem.imageGap) : 0
                        rightPadding: modelData.beside && articleItem.imageRight ? (articleItem.imageWidth + articleItem.imageGap) : 0
                        wrapMode: Text.NoWrap
                        color: root.foregroundColor
                        font.family: root.systemFont
                        font.pixelSize: Math.max(22, Math.round(root.height / 20))
                        text: modelData.text
                    }
                }
            }

            function wrappedLines(text) {
                const words = String(text).split(/\s+/).filter(Boolean);
                const lines = [];
                let line = "";
                let y = 0;
                const lineHeight = articleMetrics.height + 2;
                const narrow = articleItem.width - articleItem.imageWidth - articleItem.imageGap;
                function limit() {
                    return articleItem.hasImage && y < articleItem.imageHeight ? narrow : articleItem.width;
                }
                for (let i = 0; i < words.length; i++) {
                    const trial = line ? (line + " " + words[i]) : words[i];
                    if (line && articleMetrics.advanceWidth(trial) > limit()) {
                        lines.push({ text: line, beside: articleItem.hasImage && y < articleItem.imageHeight });
                        y += lineHeight;
                        line = words[i];
                    } else {
                        line = trial;
                    }
                }
                if (line)
                    lines.push({ text: line, beside: articleItem.hasImage && y < articleItem.imageHeight });
                return lines;
            }
        }
    }

    Repeater {
        model: root.scene
        delegate: Item {
            required property var modelData
            readonly property bool front: (modelData.z || 0) >= 2 || root.scene.length === 1
            readonly property var fitted: root.assetFullscreen && front
                ? { x: 0, y: 0, w: root.width, h: root.height }
                : root.fitPiece(
                    (modelData.x || 0) * root.width,
                    (modelData.y || 0) * root.height,
                    (modelData.width || (modelData.image ? 0.74 : 0.16)) * root.width,
                    (modelData.height || (modelData.image ? 0.56 : 0.10)) * root.height
                )
            x: fitted.x
            y: fitted.y
            width: fitted.w
            height: fitted.h
            readonly property bool media: root.pieceIsMedia(modelData)
            clip: !media
            z: root.assetFullscreen && front ? 20 : (modelData.z || 0)
            visible: false
            opacity: 0

            readonly property bool hasShape: !!(modelData.shape)
            readonly property bool lineShape: modelData.shape === "line"
            Text {
                visible: !!(modelData.text) && !hasShape && !(modelData.image)
                anchors.fill: parent
                wrapMode: Text.WordWrap
                color: root.foregroundColor
                font.family: root.systemFont
                font.pixelSize: Math.max(20, Math.min(Math.round(parent.height * 0.48), Math.round(root.height / 14)))
                text: modelData.text || ""
            }
            Image {
                id: sceneImage
                visible: !!(modelData.image)
                opacity: 0
                anchors.fill: parent
                fillMode: root.assetFullscreen ? Image.PreserveAspectCrop : Image.PreserveAspectFit
                smooth: true
                mipmap: true
                source: modelData.image ? ("file://" + modelData.image) : ""
            }
            LiftShadow {
                visible: media && !!(modelData.image)
                liftSource: sceneImage
            }
            Canvas {
                id: mark
                anchors.fill: parent
                visible: hasShape && !lineShape
                opacity: media && !(modelData.image) ? 0 : 1
                onPaint: {
                    const ctx = getContext("2d");
                    ctx.reset();
                    ctx.clearRect(0, 0, width, height);
                    ctx.fillStyle = root.accentColor;
                    ctx.strokeStyle = root.accentColor;
                    ctx.lineWidth = Math.max(2, Math.round(root.height / 360));
                    const shape = modelData.shape;
                    if (shape === "circle" || shape === "sun" || shape === "moon") {
                        const r = Math.min(width, height) * 0.32;
                        const cx = width / 2;
                        const cy = height / 2;
                        ctx.beginPath();
                        ctx.arc(cx, cy, r, 0, Math.PI * 2);
                        ctx.fill();
                        if (shape === "sun") {
                            for (let i = 0; i < 8; i++) {
                                const a = i * Math.PI / 4;
                                ctx.beginPath();
                                ctx.moveTo(cx + Math.cos(a) * r * 1.25, cy + Math.sin(a) * r * 1.25);
                                ctx.lineTo(cx + Math.cos(a) * r * 1.7, cy + Math.sin(a) * r * 1.7);
                                ctx.stroke();
                            }
                        }
                        if (shape === "moon") {
                            ctx.globalCompositeOperation = "destination-out";
                            ctx.beginPath();
                            ctx.arc(cx + r * 0.45, cy - r * 0.1, r * 0.82, 0, Math.PI * 2);
                            ctx.fill();
                            ctx.globalCompositeOperation = "source-over";
                        }
                    } else if (shape === "cloud") {
                        const s = Math.min(width, height);
                        const left = (width - s) / 2;
                        const top = (height - s) / 2;
                        ctx.lineWidth = Math.max(3, Math.round(s / 28));
                        ctx.beginPath();
                        ctx.moveTo(left + s * 0.22, top + s * 0.68);
                        ctx.bezierCurveTo(left + s * 0.02, top + s * 0.68, left + s * 0.04, top + s * 0.40, left + s * 0.26, top + s * 0.40);
                        ctx.bezierCurveTo(left + s * 0.30, top + s * 0.18, left + s * 0.58, top + s * 0.16, left + s * 0.64, top + s * 0.38);
                        ctx.bezierCurveTo(left + s * 0.86, top + s * 0.34, left + s * 0.96, top + s * 0.56, left + s * 0.78, top + s * 0.68);
                        ctx.closePath();
                        ctx.fill();
                        ctx.stroke();
                    } else if (shape === "drop") {
                        const s = Math.min(width, height);
                        const cx = width / 2;
                        const top = (height - s) / 2;
                        ctx.lineWidth = Math.max(3, Math.round(s / 28));
                        ctx.beginPath();
                        ctx.moveTo(cx, top + s * 0.08);
                        ctx.bezierCurveTo(cx + s * 0.08, top + s * 0.28, cx + s * 0.34, top + s * 0.46, cx + s * 0.34, top + s * 0.66);
                        ctx.bezierCurveTo(cx + s * 0.34, top + s * 0.88, cx - s * 0.34, top + s * 0.88, cx - s * 0.34, top + s * 0.66);
                        ctx.bezierCurveTo(cx - s * 0.34, top + s * 0.46, cx - s * 0.08, top + s * 0.28, cx, top + s * 0.08);
                        ctx.closePath();
                        ctx.fill();
                        ctx.stroke();
                        ctx.beginPath();
                        ctx.strokeStyle = root.color;
                        ctx.lineWidth = Math.max(2, Math.round(s / 36));
                        ctx.arc(cx - s * 0.08, top + s * 0.62, s * 0.10, Math.PI * 0.9, Math.PI * 1.6);
                        ctx.stroke();
                    } else {
                        ctx.strokeRect(2, 2, width - 4, height - 4);
                    }
                }
                Component.onCompleted: requestPaint()
            }
            LiftShadow {
                visible: media && hasShape && !lineShape && !(modelData.image)
                liftSource: mark
            }
            Rectangle {
                visible: lineShape
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width
                height: 2
                color: root.accentColor
            }
            transform: Translate {
                id: drift
                x: 0
            }
            SequentialAnimation {
                running: modelData.motion === "drift"
                loops: Animation.Infinite
                NumberAnimation { target: drift; property: "x"; from: 0; to: 18; duration: 1600; easing.type: Easing.InOutQuad }
                NumberAnimation { target: drift; property: "x"; from: 18; to: 0; duration: 1600; easing.type: Easing.InOutQuad }
            }
        }
    }

    // Copy of the top-left desktop switch icons. The real bar stays behind fullscreen.
    Row {
        id: desktopSwitch
        visible: !root.assetFullscreen
        z: 20
        x: 34
        y: 3
        spacing: 1
        height: 20

        Repeater {
            model: root.lastSlot
            Item {
                required property int index
                readonly property int slot: index + 1
                width: 20
                height: 20

                Text {
                    anchors.centerIn: parent
                    text: String(slot)
                    color: root.foregroundColor
                    opacity: slot === root.lastSlot ? 1 : 0.45
                    font.family: root.systemFont
                    font.pixelSize: 13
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
        id: micSignal
        visible: root.micLive && !root.assetFullscreen
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.margins: 28
        width: 40
        height: 28
        Accessible.role: Accessible.Graphic
        Accessible.name: "Microphone signal"

        Repeater {
            model: 4
            Rectangle {
                required property int index
                width: 4
                height: 4 + root.micLevel * (22 + index * 8)
                color: root.accentColor
                anchors.bottom: parent.bottom
                x: index * 9
                Behavior on height {
                    NumberAnimation { duration: 50; easing.type: Easing.OutCubic }
                }
            }
        }
    }

    Item {
        id: micBadge
        visible: root.micMissing && !root.assetFullscreen
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.margins: 28
        width: 44
        height: 44
        Accessible.role: Accessible.Graphic
        Accessible.name: "Microphone unplugged"

        Rectangle {
            anchors.fill: parent
            color: "transparent"
            border.width: 2
            border.color: root.accentColor
        }

        Rectangle {
            width: 10
            height: 16
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.top: parent.top
            anchors.topMargin: 8
            color: root.accentColor
        }

        Rectangle {
            width: 16
            height: 2
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.bottom: parent.bottom
            anchors.bottomMargin: 10
            color: root.accentColor
        }

        Rectangle {
            width: 2
            height: 8
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.bottom: parent.bottom
            anchors.bottomMargin: 10
            color: root.accentColor
        }

        Rectangle {
            width: 30
            height: 2
            color: root.foregroundColor
            anchors.centerIn: parent
            rotation: -45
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
            font.family: root.systemFont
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
                font.family: root.systemFont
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

    Shortcut { sequence: "1"; enabled: !root.passwordVisible; onActivated: root.switchDesktop(1) }
    Shortcut { sequence: "2"; enabled: !root.passwordVisible; onActivated: root.switchDesktop(2) }
    Shortcut { sequence: "3"; enabled: !root.passwordVisible; onActivated: root.switchDesktop(3) }
    Shortcut { sequence: "4"; enabled: !root.passwordVisible; onActivated: root.switchDesktop(4) }
    Shortcut { sequence: "5"; enabled: !root.passwordVisible; onActivated: root.switchDesktop(5) }
    Shortcut { sequence: "6"; enabled: !root.passwordVisible; onActivated: root.switchDesktop(6) }
    Shortcut { sequence: "7"; enabled: !root.passwordVisible; onActivated: root.switchDesktop(7) }
    Shortcut { sequence: "8"; enabled: !root.passwordVisible; onActivated: root.switchDesktop(8) }
    Shortcut { sequence: "9"; enabled: !root.passwordVisible; onActivated: root.switchDesktop(9) }
    Shortcut { sequence: "0"; enabled: !root.passwordVisible; onActivated: root.switchDesktop(root.lastSlot) }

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
