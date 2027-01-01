// SPDX-License-Identifier: MIT

import QtQml
import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Dialogs
import org.kde.kirigami as Kirigami

import io.github.octodillo.daw

Kirigami.ApplicationWindow {
    id: root

    // Set from C++ (see kadence.cpp).
    required property var aboutData
    required property bool smokeTest
    required property bool benchmark
    required property bool benchmarkLanes
    required property string screenshotDir
    required property url testScript
    // A test is driving the app: it must not touch the user's recent list
    // or autosaves, nor be asked about unsaved work.
    readonly property bool underTest: smokeTest || screenshotDir !== "" || testScript.toString() !== ""

    // A project that was never named or saved has an empty name. This is %1
    // in the window titles below.
    readonly property string projectName: Project.name || i18nc("@title:window name of a new, unsaved project", "Untitled")

    title: Project.modified ? i18nc("@title:window %1 is the project name", "%1 [modified] — Kadence", projectName)
                            : i18nc("@title:window %1 is the project name", "%1 — Kadence", projectName)
    width: Kirigami.Units.gridUnit * 55
    height: Kirigami.Units.gridUnit * 35
    minimumWidth: Kirigami.Units.gridUnit * 22
    // The width of the track headers, beside the timeline and beside the
    // notes alike; a narrow window leaves the editor a share.
    readonly property real trackHeaderWidth: Math.min(Kirigami.Units.gridUnit * 23, width - Kirigami.Units.gridUnit * 8)
    minimumHeight: Kirigami.Units.gridUnit * 18

    // The window's own actions and their keys. They belong to an item and
    // not to the window itself: Qt lets an open dialog, menu or other
    // popup that Escape closes block the shortcut of an action whose
    // parents lead to an item, so a key pressed in a dialog does not act
    // on the project behind it.
    Item {
        id: windowActions

        readonly property list<Kirigami.Action> pageActions: [
            Kirigami.Action {
                id: arrangeAction
                text: i18nc("@action:inmenu", "Arrange")
                icon.name: "view-media-track"
                shortcut: "Ctrl+1"
                checkable: true
                checked: true
                onTriggered: root.showPage(arrangePage, arrangeAction)
            },
            Kirigami.Action {
                id: mixAction
                text: i18nc("@action:inmenu", "Mix")
                icon.name: "view-media-equalizer"
                shortcut: "Ctrl+2"
                checkable: true
                onTriggered: root.showPage(mixPage, mixAction)
            },
            Kirigami.Action {
                id: editAction
                text: i18nc("@action:inmenu", "Edit")
                icon.name: "editor"
                shortcut: "Ctrl+3"
                checkable: true
                onTriggered: root.showPage(editPage, editAction)
            }
        ]

        // Shared by every page: Play and Record on the toolbars, the rest in
        // the drawer.
        readonly property TransportActions transport: TransportActions {
            keys: root.keyFocus
        }

        readonly property list<Kirigami.Action> fileActions: [
            Kirigami.Action {
                text: i18nc("@action:inmenu", "New Project")
                icon.name: "document-new"
                shortcut: StandardKey.New
                onTriggered: root.whenChangesHandled(() => Project.newProject())
            },
            Kirigami.Action {
                text: i18nc("@action:inmenu", "Open Project…")
                icon.name: "document-open"
                shortcut: StandardKey.Open
                onTriggered: openDialog.open()
            },
            Kirigami.Action {
                // A project is a folder. A file dialog can't pick one whose name
                // ends in .kadence (the filter makes it look like a file), and
                // without the project file inside it there's nothing to pick,
                // so offer the folder itself too.
                text: i18nc("@action:inmenu", "Open Project Folder…")
                icon.name: "folder-open"
                onTriggered: openFolderDialog.open()
            },
            Kirigami.Action {
                text: i18nc("@action:inmenu", "Save")
                icon.name: "document-save"
                shortcut: StandardKey.Save
                onTriggered: root.save()
            },
            Kirigami.Action {
                text: i18nc("@action:inmenu", "Save As…")
                icon.name: "document-save-as"
                shortcut: StandardKey.SaveAs
                onTriggered: saveDialog.open()
            },
            Kirigami.Action {
                text: i18nc("@action:inmenu", "Export Song…")
                icon.name: "document-export"
                shortcut: "Ctrl+Shift+E"
                onTriggered: root.openExport()
            }
        ]

        // Filled from Project.recentProjects by recentInstantiator.
        readonly property Kirigami.Action openRecentAction: Kirigami.Action {
            text: i18nc("@action:inmenu", "Open Recent")
            icon.name: "document-open-recent"
            enabled: Project.recentProjects.length > 0
        }

        readonly property Kirigami.Action collectAction: Kirigami.Action {
            text: i18nc("@action:inmenu", "Collect Audio Files")
            icon.name: "folder-download"
            tooltip: i18nc("@info:tooltip", "Copy the audio files the project uses from elsewhere into its folder, so it can be moved or shared")
            enabled: Project.savedBefore && Project.externalCount > 0
            onTriggered: {
                const n = Project.collectFiles();
                if (n > 0) {
                    showPassiveNotification(i18ncp("@info", "Copied %1 audio file into the project.",
                                                   "Copied %1 audio files into the project.", n));
                }
            }
        }

        readonly property Kirigami.Action findMissingAction: Kirigami.Action {
            text: i18nc("@action:inmenu", "Find Missing Audio Files…")
            icon.name: "edit-find"
            visible: Project.missingCount > 0
            onTriggered: relinkDialog.open()
        }

        readonly property list<Kirigami.Action> historyActions: [
            Kirigami.Action {
                text: Project.canUndo ? i18nc("@action:inmenu %1 is an edit, like Move Clip", "Undo %1", editNames.name(Project.undoText))
                                      : i18nc("@action:inmenu", "Undo")
                icon.name: "edit-undo"
                shortcut: StandardKey.Undo
                enabled: Project.canUndo
                onTriggered: Project.undo()
            },
            Kirigami.Action {
                text: Project.canRedo ? i18nc("@action:inmenu %1 is an edit, like Move Clip", "Redo %1", editNames.name(Project.redoText))
                                      : i18nc("@action:inmenu", "Redo")
                icon.name: "edit-redo"
                shortcut: StandardKey.Redo
                enabled: Project.canRedo
                onTriggered: Project.redo()
            }
        ]

        readonly property Kirigami.Action settingsAction: Kirigami.Action {
            text: i18nc("@action:inmenu", "Configure Kadence…")
            icon.name: "configure"
            shortcut: StandardKey.Preferences
            onTriggered: root.openSettings(SettingsPage.Tab.General)
        }

        // Shown in the drawer like the pages: checked while About is open.
        readonly property Kirigami.Action aboutAction: Kirigami.Action {
            text: i18nc("@action:inmenu", "About Kadence")
            icon.name: "help-about"
            checkable: true
            onTriggered: root.openAbout()
        }

        readonly property Kirigami.Action quitAction: Kirigami.Action {
            text: i18nc("@action:inmenu", "Quit")
            icon.name: "application-exit"
            shortcut: StandardKey.Quit
            // Through the window, so unsaved changes are asked about.
            onTriggered: root.close()
        }
    }

    readonly property alias pageActions: windowActions.pageActions
    readonly property alias transport: windowActions.transport
    readonly property alias fileActions: windowActions.fileActions
    readonly property alias openRecentAction: windowActions.openRecentAction
    readonly property alias collectAction: windowActions.collectAction
    readonly property alias findMissingAction: windowActions.findMissingAction
    readonly property alias historyActions: windowActions.historyActions
    readonly property alias settingsAction: windowActions.settingsAction
    readonly property alias aboutAction: windowActions.aboutAction
    readonly property alias quitAction: windowActions.quitAction

    // Which keys the focused control wants for itself (see KeyFocus).
    readonly property KeyFocus keyFocus: KeyFocus {
        item: root.activeFocusItem
        list: root.globalDrawer.contentItem
    }

    readonly property Kirigami.Action playAction: transport.play
    readonly property Kirigami.Action recordAction: transport.record

    Instantiator {
        id: recentInstantiator
        model: Project.recentProjects
        delegate: Kirigami.Action {
            required property int index
            required property string modelData
            text: Project.fileName(modelData)
            tooltip: modelData
            icon.name: "folder-sound"
            onTriggered: root.openRecent(index)
        }
        onObjectAdded: rebuild()
        onObjectRemoved: rebuild()
        function rebuild(): void {
            const list = [];
            for (let i = 0; i < count; ++i) {
                if (objectAt(i)) {
                    list.push(objectAt(i));
                }
            }
            root.openRecentAction.children = list;
        }
    }

    function save(): void {
        if (!Project.savedBefore) {
            saveDialog.open();
            return;
        }
        notify(Project.save());
    }

    FileDialog {
        id: openDialog
        title: i18nc("@title:window", "Open Project")
        currentFolder: AppSettings.projectFolderUrl
        nameFilters: [i18nc("@item:inlistbox", "Kadence projects (*.kadence)")]
        onAccepted: {
            const url = selectedFile;
            root.whenChangesHandled(() => root.opened(Project.openProject(url), url));
        }
    }

    FolderDialog {
        id: openFolderDialog
        title: i18nc("@title:window", "Open Project Folder")
        onAccepted: {
            const url = selectedFolder;
            root.whenChangesHandled(() => root.opened(Project.openProject(url), url));
        }
    }

    FileDialog {
        id: saveDialog
        title: i18nc("@title:window", "Save Project As")
        currentFolder: AppSettings.projectFolderUrl
        fileMode: FileDialog.SaveFile
        nameFilters: [i18nc("@item:inlistbox", "Kadence projects (*.kadence)")]
        // Runs after a successful save, when saving was asked for before
        // closing or replacing the project.
        property var then: null
        onAccepted: {
            const result = Project.saveAs(selectedFile);
            root.notify(result);
            const next = then;
            then = null;
            if (result.context === undefined && next) {
                next();
            }
        }
        onRejected: then = null
    }

    // Runs `proceed` once the project's unsaved changes are saved or the
    // user chose to discard them; not at all if they cancel.
    function whenChangesHandled(proceed: var): void {
        if (!Project.hasUnsavedWork()) {
            proceed();
            return;
        }
        unsavedDialog.proceed = proceed;
        unsavedDialog.open();
    }

    Kirigami.PromptDialog {
        id: unsavedDialog
        property var proceed: null
        title: i18nc("@title:window", "Save Changes?")
        subtitle: i18nc("@info %1 is the project name",
                        "The project “%1” has been modified. Do you want to save your changes or discard them?",
                        root.projectName)
        standardButtons: Kirigami.Dialog.Save | Kirigami.Dialog.Discard | Kirigami.Dialog.Cancel
        onAccepted: {
            const next = proceed;
            proceed = null;
            if (!Project.savedBefore) {
                saveDialog.then = next;
                saveDialog.open();
                return;
            }
            const result = Project.save();
            root.notify(result);
            if (result.context === undefined) {
                next();
            }
        }
        onDiscarded: {
            const next = proceed;
            proceed = null;
            close();
            next();
        }
        onRejected: proceed = null
    }

    // After opening a project: offer to recover unsaved changes it holds,
    // say why it failed, or offer to find missing audio files.
    function opened(result: var, url: url): void {
        if (result.context === Project.OpenContext && result.reason === Project.AutosavePending) {
            autosaveDialog.url = url;
            autosaveDialog.open();
            return;
        }
        notify(result);
        if (result.context === undefined && Project.missingCount > 0) {
            relinkDialog.open();
        }
    }

    function openRecent(index: int): void {
        const url = Project.recentUrl(index);
        root.whenChangesHandled(() => root.opened(Project.openRecent(url), url));
    }

    Kirigami.PromptDialog {
        id: autosaveDialog
        property url url
        title: i18nc("@title:window", "Recover Unsaved Changes?")
        subtitle: i18nc("@info",
                        "This project has changes from a session that ended without saving. Recover them, or open the last saved version and discard them?")
        standardButtons: Kirigami.Dialog.Cancel
        customFooterActions: [
            Kirigami.Action {
                text: i18nc("@action:button", "Recover")
                icon.name: "document-revert"
                onTriggered: {
                    autosaveDialog.close();
                    root.opened(Project.recoverProject(autosaveDialog.url), autosaveDialog.url);
                }
            },
            Kirigami.Action {
                text: i18nc("@action:button", "Open Saved Version")
                icon.name: "edit-delete"
                onTriggered: {
                    autosaveDialog.close();
                    root.opened(Project.openDiscardingAutosave(autosaveDialog.url), autosaveDialog.url);
                }
            }
        ]
    }

    RelinkDialog {
        id: relinkDialog
        onRelinked: (count) => {
            if (count > 0 && Project.missingCount > 0) {
                root.showPassiveNotification(i18ncp("@info", "Found %1 file.", "Found %1 files.", count));
            }
        }
    }

    RecoveryDialog {
        id: recoveryDialog
        onRecovered: (result) => {
            root.notify(result);
            if (result.context === undefined && Project.missingCount > 0) {
                relinkDialog.open();
            }
        }
    }

    // For the self test.
    readonly property alias relinkDialog: relinkDialog
    readonly property alias recoveryDialog: recoveryDialog
    readonly property alias unsavedDialog: unsavedDialog
    readonly property alias pluginBrowser: pluginBrowser

    // Set once the user agreed to close with the project as it is.
    property bool closeConfirmed: false

    onClosing: (close) => {
        if (!closeConfirmed && !underTest && Project.hasUnsavedWork()) {
            close.accepted = false;
            whenChangesHandled(() => {
                root.closeConfirmed = true;
                // Later: a close asked for while this one is still being
                // refused does nothing.
                Qt.callLater(root.close);
            });
            return;
        }
        Project.shutdown();
    }


    // One browser for every place that adds a plugin; see browsePlugins().
    PluginBrowser {
        id: pluginBrowser
        property var pickHandler: null
        onChosen: (format, pluginId, name) => {
            if (pickHandler) {
                pickHandler(format, pluginId, name);
            }
        }
        onClosed: pickHandler = null
        onConfigureRequested: root.openSettings(SettingsPage.Tab.Audio)
    }

    Kirigami.Action {
        id: separatorAction
        separator: true
    }

    globalDrawer: Kirigami.GlobalDrawer {
        title: i18nc("@title", "Kadence")
        titleIcon: "io.github.octodillo.daw"
        modal: !root.wideScreen
        collapsible: true
        showHeaderWhenCollapsed: true
        actions: [
            root.fileActions[0],
            root.fileActions[1],
            root.openRecentAction,
            root.fileActions[2],
            root.fileActions[3],
            root.fileActions[4],
            root.collectAction,
            root.findMissingAction,
            separatorAction,
            root.historyActions[0],
            root.historyActions[1],
            separatorAction,
            root.transport.menu,
            separatorAction,
            arrangeAction,
            mixAction,
            editAction,
            separatorAction,
            root.settingsAction,
            root.aboutAction,
            root.quitAction
        ]
    }

    pageStack.initialPage: arrangePage
    pageStack.globalToolBar.style: Kirigami.ApplicationHeaderStyle.ToolBar
    pageStack.columnView.columnResizeMode: Kirigami.ColumnView.SingleColumn

    // The status line is on the Arrange page; elsewhere (recording from
    // the Mix or Edit page, a mixer error) a new message pops up instead.
    Connections {
        target: Project
        function onStatusChanged() {
            if (root.pageStack.currentItem !== arrangePage) {
                root.notify(Project.status);
            }
        }
    }

    ArrangePage {
        id: arrangePage
        visible: false
        notesInFront: root.pageStack.currentItem === editPage
        transportActions: [root.playAction, root.recordAction]
        onRecentActivated: (index) => root.openRecent(index)
    }
    MixPage {
        id: mixPage
        visible: false
        transportActions: [root.playAction, root.recordAction]
    }
    EditPage {
        id: editPage
        visible: false
        transportActions: [root.playAction, root.recordAction]
        onInstrumentWanted: arrangePage.addTrack(Tracks.InstrumentTrack)
    }

    // Double-clicking an instrument's row in the arrange view shows its
    // notes there in the editor.
    Connections {
        target: arrangePage.view
        function onNotesOpened() { root.showPage(editPage, editAction); }
    }

    Component {
        id: aboutComponent
        Kirigami.AboutPage {
            id: aboutPage
            objectName: "aboutPage"
            aboutData: root.aboutData

            // Escape closes it too, besides the back button (and Back,
            // which the page stack handles) and picking a page in the
            // drawer. Only while it is on top: it stays visible during
            // transitions, and on a phone Settings can be pushed over it.
            Shortcut {
                sequence: StandardKey.Cancel
                enabled: aboutPage.visible
                onActivated: root.closeAbout()
            }
        }
    }

    EngineErrorText {
        id: engineError
    }

    // The one dialog that picks a file for a sampler, here and not in the
    // row that asks: the row may be gone by the time a file is picked.
    AudioFileDialog {
        id: sampleDialog
        // The sampler's ID, and the place on its list the file goes to;
        // -1 adds it to the list.
        property string sampler
        property int at: -1
        title: at < 0 ? i18nc("@title:window", "Add Sample") : i18nc("@title:window", "Replace Sample")
        onAccepted: take(selectedFile)
        // Gives the sampler the file.
        function take(file: url): void {
            if (at < 0) {
                Tracks.addSample(sampler, file);
            } else {
                Tracks.replaceSample(sampler, at, file);
            }
        }
    }

    // Asks for an audio file for the sampler `sampler`: in place of the
    // sample at place `at` on its list, or as another one when `at` is -1.
    function pickSample(sampler: string, at: int): AudioFileDialog {
        sampleDialog.sampler = sampler;
        sampleDialog.at = at;
        sampleDialog.open();
        return sampleDialog;
    }

    ExportDialog {
        id: exportDialog
        onExportFinished: message => root.notify(message)
    }

    function openExport(): ExportDialog {
        exportDialog.open();
        return exportDialog;
    }

    ProjectMessageText {
        id: projectMessage
    }

    EditNames {
        id: editNames
    }

    // Shows a message map from Project, if it holds one.
    function notify(message: var): void {
        const text = projectMessage.text(message);
        if (text !== "") {
            showPassiveNotification(text, "long");
        }
    }

    // Audio trouble the user did not cause from the settings page (those
    // errors show there): say so wherever they are, with a way to fix it.
    function notifyEngineError(): void {
        switch (Engine.errorContext) {
        case Engine.StartupFallback:
        case Engine.StartupFailed:
        case Engine.AudioFailed:
            showPassiveNotification(engineError.text, "long",
                                    i18nc("@action:button", "Audio Settings…"),
                                    () => root.openSettings(SettingsPage.Tab.Audio));
            break;
        }
    }

    Component.onCompleted: {
        PluginEditors.setTitles(
            // The placeholders stay for the window titles to fill in.
            i18nc("@title:window a plugin's own editor; %1 is the device, %2 its track", "%1 — %2", "%1", "%2"),
            i18nc("@title name of the master bus", "Master"));
        notifyEngineError();
        if (!underTest) {
            Project.startSession();
            if (Project.recoveryCount > 0) {
                recoveryDialog.open();
            }
        }
    }

    Connections {
        target: Engine
        function onErrorContextChanged(): void {
            root.notifyEngineError();
        }
    }

    // Goes to the settings of device `id`: the rows under its track, on
    // the page that lists that track with its rows (see
    // Tracks.revealDevice), scrolled into view.
    function revealDevice(id: string): void {
        const at = Tracks.revealDevice(id);
        if (at.besideNotes === undefined) {
            return;
        }
        if (at.besideNotes) {
            showPage(editPage, editAction);
            editPage.revealRow(at.row, at.heading);
        } else {
            showPage(arrangePage, arrangeAction);
            arrangePage.revealRow(at.row, at.heading);
        }
    }

    // The plugin windows the user closed themselves, and plugins that
    // came or went: a device's heading shows its window's button on
    // whichever page lists it, so they are asked about all the time.
    Connections {
        target: UiClock
        function onSlow(): void {
            PluginEditors.refresh();
        }
    }

    function showPage(page: Kirigami.Page, action: Kirigami.Action): void {
        // Picking a page leaves About, as it would leave any other page.
        while (pageStack.layers.depth > 1) {
            pageStack.layers.pop();
        }
        if (pageStack.currentItem !== page) {
            pageStack.replace(page);
        }
        syncPageChecks();
    }

    // The drawer marks the view on screen: About while it is open, else
    // the current page. Clicking a checked entry unchecks it, so set every
    // entry each time.
    function syncPageChecks(): void {
        // A layer (About, or Settings on a phone) covers the page.
        const covered = pageStack.layers.depth > 1;
        aboutAction.checked = covered && pageStack.layers.currentItem?.objectName === "aboutPage";
        const pages = [arrangePage, mixPage, editPage];
        for (let i = 0; i < pageActions.length; ++i) {
            pageActions[i].checked = !covered && pageStack.currentItem === pages[i];
        }
    }

    Connections {
        target: root.pageStack.layers
        function onCurrentItemChanged(): void {
            root.syncPageChecks();
        }
    }

    // Opens the plugin browser on `kind` (a Plugins.PluginKind);
    // `pick(format, pluginId, name)` runs when the user chooses one.
    function browsePlugins(kind: int, pick: var): var {
        pluginBrowser.kind = kind;
        pluginBrowser.pickHandler = pick;
        pluginBrowser.open();
        return pluginBrowser;
    }

    // Opens the plugin browser on `kind` for the Mixer's strip with the
    // `stripId` role `strip`; `pick(row, format, pluginId, name)` runs with
    // the strip's row when the user chooses a plugin. That row may not be
    // the one the strip had when the browser opened (a track added, removed
    // or moved meanwhile); nothing runs if the strip is gone.
    function browsePluginsForStrip(kind: int, strip: string, pick: var): var {
        return browsePlugins(kind, (format, pluginId, name) => {
            Mixer.sync();
            const row = Mixer.rowOf(strip);
            if (row >= 0) {
                pick(row, format, pluginId, name);
            }
        });
    }

    // Opens the plugin browser to add an effect to the strip `strip`.
    function browseEffectPlugins(strip: string): var {
        return browsePluginsForStrip(Plugins.EffectPlugin, strip, (row, format, pluginId, name) => {
            Mixer.addPluginInsert(row, format, pluginId, name);
        });
    }

    // Opens the plugin browser to choose the instrument of the strip `strip`.
    function browseInstrumentPlugins(strip: string): var {
        return browsePluginsForStrip(Plugins.InstrumentPlugin, strip, (row, format, pluginId) => {
            // The browser and this list come from the same scan.
            Instruments.refresh();
            const choice = Instruments.rowOf(format, pluginId);
            if (choice >= 0) {
                Mixer.setInstrument(row, choice, Instruments.revision);
            }
        });
    }

    // Opens the settings on `tab`, a SettingsPage.Tab.
    function openSettings(tab: int): Item {
        return pageStack.pushDialogLayer(Qt.resolvedUrl("SettingsPage.qml"), { currentTab: tab }, {
            title: i18nc("@title:window", "Configure — Kadence"),
            width: Kirigami.Units.gridUnit * 32,
            height: Kirigami.Units.gridUnit * 24
        });
    }

    function closeAbout(): void {
        if (pageStack.layers.currentItem?.objectName === "aboutPage") {
            pageStack.layers.pop();
        }
    }

    function openAbout(): Item {
        // The drawer stays clickable next to the layer on a wide window, so
        // don't stack a second About page on the first.
        // instanceof does not match QML-defined Kirigami types, so compare
        // the objectName set on aboutComponent instead.
        if (pageStack.layers.currentItem?.objectName === "aboutPage") {
            syncPageChecks();
            return pageStack.layers.currentItem;
        }
        return pageStack.layers.push(aboutComponent);
    }

    // `--smoke-test` and `--screenshot-dir`: walk through the app, check the
    // Rust bridge, optionally save screenshots, then quit. Used by CI.
    Loader {
        active: root.smokeTest || root.screenshotDir !== ""
        sourceComponent: SelfTest {
            window: root
        }
    }

    // `--test-script`: a QML file from outside the app that drives it and
    // quits (see tests/script).
    Loader {
        active: root.testScript.toString() !== ""
        source: root.testScript
        onLoaded: item.window = root
        onStatusChanged: {
            if (status === Loader.Error) {
                Qt.exit(1);
            }
        }
    }

    // `--benchmark`: frame times while scrolling a large project.
    Loader {
        active: root.benchmark
        sourceComponent: Benchmark {
            window: root
            lanes: root.benchmarkLanes
        }
    }
}
