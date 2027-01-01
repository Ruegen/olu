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
        recognizing: false,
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
    property bool speakersReady: false
    property real micLevel: 0
    property bool recognizing: false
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

    function omiWidth() { return root.articleMode ? 108 : 300 }
    function omiHeight() { return root.articleMode ? 108 : 300 }
    function omiX() {
        if (root.articleMode)
            return 42
        return (root.width - omiWidth()) / 2 + (root.lineText ? -220 : 0)
    }
    function omiY() {
        if (root.articleMode)
            return root.height - omiHeight() - 42
        return (root.height - omiHeight()) / 2
    }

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
            const ol = omiX() - root.oluGap;
            const ot = omiY() - root.oluGap - root.shadowPadBottom;
            const oright = omiX() + omiWidth() + root.oluGap;
            const overlap = x < oright && x + w + root.shadowPadRight > ol && y + h + root.shadowPadBottom > ot && y < omiY() + omiHeight() + root.oluGap;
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
        const oluRight = omiX() + omiWidth() + root.oluGap;
        const oluTop = omiY() - root.oluGap;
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
            // The visible face is the Omi window. The talk canvas only posts the place.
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
            root.speakersReady = root.state.speakers_ready === true;
            root.recognizing = root.state.recognizing === true;
            root.pushOmiPlace();
            if (root.state.reaction && root.state.reaction !== root.seenReaction) {
                root.seenReaction = root.state.reaction;
                root.omiReaction = root.state.reaction;
                root.omiReactionSeq += 1;
            } else if (!root.state.reaction) {
                root.seenReaction = "";
                root.omiReaction = "";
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
                if (next.seq !== undefined && next.seq !== null)
                    root.micSeq = next.seq;
            } catch (err) {
                // A bad body must not be asked for again until the mic changes.
                const header = xhr.getResponseHeader("X-Olu-Seq");
                if (header === null || header === "")
                    return;
                root.micSeq = Number(header);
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
    property string seenReaction: ""

    function omiFace() {
        const mode = root.talkMode || "idle"
        // Waiting on a reply uses the thinking face. Speech has no kit face, so it stays idle.
        if (mode === "speaking")
            return "idle"
        if (mode === "thinking" || mode === "working" || mode === "listening" || mode === "confused" || mode === "sudo" || mode === "idle")
            return mode
        return "idle"
    }

    function pushOmiPlace() {
        if (!root.endpoint)
            return
        const xhr = new XMLHttpRequest()
        xhr.open("POST", root.endpoint + "/omi-place")
        xhr.send(JSON.stringify({
            x: Math.round(root.omiX()),
            y: Math.round(root.omiY()),
            w: Math.round(root.omiWidth()),
            h: Math.round(root.omiHeight()),
            mode: root.omiFace(),
            color: String(root.accentColor),
            visible: root.speakersReady && !root.assetFullscreen,
            reaction: root.omiReaction,
            reaction_seq: root.omiReactionSeq,
            bouncing: root.bouncing,
            screen_w: root.width,
            screen_h: root.height
        }))
    }

    onArticleModeChanged: root.pushOmiPlace()
    onTalkModeChanged: root.pushOmiPlace()
    onWidthChanged: root.pushOmiPlace()
    onHeightChanged: root.pushOmiPlace()
    onBouncingChanged: root.pushOmiPlace()
    onOmiReactionSeqChanged: root.pushOmiPlace()
    onAccentColorChanged: root.pushOmiPlace()
    onVideoFullscreenChanged: root.pushOmiPlace()

    property string shownLine: ""

    onLineTextChanged: root.beginLineFade()

    function beginLineFade() {
        // Stay fully visible. When the next line arrives, the old line fades out
        // while the new line fades in.
        root.pushOmiPlace();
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
        x: (root.state.place_width || 0) > 0 ? Math.round((root.state.place_x || 0) * root.width) : root.omiX() + root.omiWidth() + 28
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
        x: (root.state.place_width || 0) > 0 ? Math.round((root.state.place_x || 0) * root.width) : root.omiX() + root.omiWidth() + 28
        y: (root.state.place_width || 0) > 0 ? Math.round((root.state.place_y || 0) * root.height) : (root.height - height) / 2
        width: (root.state.place_width || 0) > 0 ? Math.round(root.state.place_width * root.width) : Math.min(420, root.width * 0.36)
        wrapMode: Text.WordWrap
        color: root.foregroundColor
        font.family: root.systemFont
        font.pixelSize: 28
        text: root.shownLine
    }

    // Video plays in its own mpv window. The talk window does not copy frames.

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
        id: recognitionSpinner
        visible: root.micLive && !root.assetFullscreen
        anchors.verticalCenter: micSignal.verticalCenter
        anchors.right: micSignal.left
        anchors.rightMargin: 10
        width: 16
        height: 16
        Accessible.role: Accessible.Graphic
        Accessible.name: root.recognizing ? "Recognizing speech" : "Recognition idle"

        Rectangle {
            id: spinnerRing
            anchors.fill: parent
            radius: 0
            color: "transparent"
            border.width: 2
            border.color: root.accentColor
            opacity: root.recognizing ? 1 : 0.45

            RotationAnimation on rotation {
                from: 0
                to: 360
                duration: 900
                loops: Animation.Infinite
                running: root.recognizing && recognitionSpinner.visible
            }
        }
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
