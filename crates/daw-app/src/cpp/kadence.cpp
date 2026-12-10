#include "daw-app/src/cpp/kadence.h"
#include "daw-app/src/ffi.cxx.h"

#include <QApplication>
#include <QByteArray>
#include <QClipboard>
#include <QCommandLineParser>
#include <QDir>
#include <QFile>
#include <QIcon>
#include <QMimeData>
#include <QQmlApplicationEngine>
#include <QQuickWindow>
#include <QQuickStyle>
#include <QStandardPaths>
#include <QString>
#include <QTemporaryDir>
#include <QUrl>

#include <KAboutData>
#include <KColorScheme>
#include <KConfigGroup>
#include <KCrash>
#include <KIconTheme>
#include <KLocalizedQmlContext>
#include <KLocalizedString>
#include <KSharedConfig>

#include <memory>
#include <vector>

namespace kadence {

namespace {

QString toQString(rust::Str s)
{
    return QString::fromUtf8(s.data(), static_cast<qsizetype>(s.size()));
}

// Outside Plasma no platform theme applies a KDE color scheme, so honour
// --color-scheme (a scheme name such as "BreezeDark") ourselves.
void applyColorScheme(const QString &name)
{
    const QString path = QStandardPaths::locate(QStandardPaths::GenericDataLocation,
                                                QStringLiteral("color-schemes/%1.colors").arg(name));
    if (path.isEmpty()) {
        qWarning("color scheme %s not found", qPrintable(name));
        return;
    }
    // The same two steps KColorSchemeManager takes: the palette for QStyle,
    // and the path that qqc2-desktop-style reads Kirigami.Theme colors from.
    qApp->setProperty("KDE_COLOR_SCHEME_PATH", path);
    QApplication::setPalette(KColorScheme::createApplicationPalette(KSharedConfig::openConfig(path)));
}

} // namespace

int runApplication(rust::Slice<const uint8_t> args, rust::Str version)
{
    // QApplication keeps references to argc and argv for its whole life.
    std::vector<QByteArray> storage;
    const auto *bytes = reinterpret_cast<const char *>(args.data());
    for (std::size_t start = 0, i = 0; i < args.size(); ++i) {
        if (bytes[i] == '\0') {
            storage.emplace_back(bytes + start, static_cast<qsizetype>(i - start));
            start = i + 1;
        }
    }
    std::vector<char *> argv;
    for (auto &arg : storage) {
        argv.push_back(arg.data());
    }
    int argc = static_cast<int>(argv.size());
    argv.push_back(nullptr);

    // --smoke-test tries out audio settings, which are saved to kadencerc, so
    // it must never run against the user's config (Flatpak sets
    // XDG_CONFIG_HOME to the app's real one). Use $KADENCE_SMOKE_TEST_CONFIG
    // when a test wants to read the result back, or else a throwaway
    // directory. This has to happen before anything opens a KConfig, so look
    // for the flag before QCommandLineParser runs.
    std::unique_ptr<QTemporaryDir> smokeConfig;
    for (std::size_t i = 1; i < storage.size() && storage[i] != QByteArrayLiteral("--"); ++i) {
        if (storage[i] != QByteArrayLiteral("--smoke-test")) {
            continue;
        }
        QByteArray dir = qgetenv("KADENCE_SMOKE_TEST_CONFIG");
        if (dir.isEmpty()) {
            smokeConfig = std::make_unique<QTemporaryDir>();
            if (!smokeConfig->isValid()) {
                qWarning("cannot create a config directory for the smoke test");
                return 1;
            }
            dir = QFile::encodeName(smokeConfig->path());
        }
        qputenv("XDG_CONFIG_HOME", dir);
        break;
    }

    if (qEnvironmentVariableIsEmpty("QT_QUICK_CONTROLS_STYLE")) {
        QQuickStyle::setStyle(QStringLiteral("org.kde.desktop"));
    }
    QQuickStyle::setFallbackStyle(QStringLiteral("Fusion"));

    // Outside Plasma, still use Breeze icons recolored to match the palette.
    KIconTheme::initTheme();
    QApplication app(argc, argv.data());
    // Plasma's platform theme picks the widget style; elsewhere default to
    // Breeze so qqc2-desktop-style controls look the same.
    if (!qEnvironmentVariable("XDG_CURRENT_DESKTOP").contains(QLatin1String("KDE"), Qt::CaseInsensitive)
        && qEnvironmentVariableIsEmpty("QT_STYLE_OVERRIDE")) {
        QApplication::setStyle(QStringLiteral("breeze"));
    }
    KLocalizedString::setApplicationDomain("kadence");

    KAboutData about(QStringLiteral("kadence"),
                     i18nc("@title", "Kadence"),
                     toQString(version),
                     i18n("Make music on the Plasma desktop"),
                     KAboutLicense::GPL_V3,
                     i18n("© 2026 The Kadence developers"));
    about.setLicense(KAboutLicense::GPL_V3, KAboutLicense::OrLaterVersions);
    about.setHomepage(QStringLiteral("https://github.com/Octodillo/Kadence"));
    about.setBugAddress(QByteArrayLiteral("https://github.com/Octodillo/Kadence/issues"));
    about.setOrganizationDomain(QByteArrayLiteral("octodillo.github.io"));
    about.setDesktopFileName(QStringLiteral("io.github.octodillo.daw"));
    about.addAuthor(i18n("The Kadence developers"), QString(), QString(),
                    QStringLiteral("https://github.com/Octodillo/Kadence"));
    about.setTranslator(i18nc("NAME OF TRANSLATORS", "Your names"),
                        i18nc("EMAIL OF TRANSLATORS", "Your emails"));
    KAboutData::setApplicationData(about);
    QApplication::setWindowIcon(QIcon::fromTheme(QStringLiteral("io.github.octodillo.daw"),
                                                 QIcon::fromTheme(QStringLiteral("audio-x-generic"))));

    KCrash::initialize();

    QCommandLineParser parser;
    about.setupCommandLine(&parser);
    QCommandLineOption colorSchemeOption(QStringLiteral("color-scheme"),
                                         i18n("Use this color scheme instead of the desktop's."),
                                         i18nc("@info:shell", "name"));
    QCommandLineOption smokeTestOption(QStringLiteral("smoke-test"));
    smokeTestOption.setFlags(QCommandLineOption::HiddenFromHelp);
    QCommandLineOption screenshotOption(QStringLiteral("screenshot-dir"));
    screenshotOption.setValueName(QStringLiteral("dir"));
    screenshotOption.setFlags(QCommandLineOption::HiddenFromHelp);
    // Scrolls and zooms a 200 tracks x 50 clips project for a few seconds,
    // prints frame times, and quits. No input is injected.
    QCommandLineOption benchmarkOption(QStringLiteral("benchmark"));
    benchmarkOption.setFlags(QCommandLineOption::HiddenFromHelp);
    // The same, with every track's volume and pan lanes shown.
    QCommandLineOption benchmarkLanesOption(QStringLiteral("benchmark-lanes"));
    benchmarkLanesOption.setFlags(QCommandLineOption::HiddenFromHelp);
    // A QML file laid over the window, which drives the app and quits: tests
    // that need what the app must not depend on (injected touches).
    QCommandLineOption testScriptOption(QStringLiteral("test-script"));
    testScriptOption.setValueName(QStringLiteral("file"));
    testScriptOption.setFlags(QCommandLineOption::HiddenFromHelp);
    parser.addOptions({colorSchemeOption, smokeTestOption, screenshotOption, benchmarkOption, benchmarkLanesOption,
                       testScriptOption});
    parser.process(app);
    about.processCommandLine(&parser);

    if (parser.isSet(colorSchemeOption)) {
        applyColorScheme(parser.value(colorSchemeOption));
    }

    // Test and benchmark runs use the real audio server, but are not heard.
    const bool benchmark = parser.isSet(benchmarkOption) || parser.isSet(benchmarkLanesOption);
    if (parser.isSet(smokeTestOption)) {
        useQuietAudio("smoke-test");
    } else if (parser.isSet(screenshotOption)) {
        useQuietAudio("screenshots");
    } else if (benchmark) {
        useQuietAudio("benchmark");
    } else if (parser.isSet(testScriptOption)) {
        useQuietAudio("test-script");
    }

    QQmlApplicationEngine engine;
    KLocalization::setupLocalizedContext(&engine);
    QObject::connect(&engine, &QQmlApplicationEngine::objectCreationFailed, &app,
                     [] { QCoreApplication::exit(1); }, Qt::QueuedConnection);
    QString screenshotDir;
    if (parser.isSet(screenshotOption)) {
        screenshotDir = QDir(parser.value(screenshotOption)).absolutePath();
        QDir().mkpath(screenshotDir);
    }
    engine.setInitialProperties({
        {QStringLiteral("aboutData"), QVariant::fromValue(engine.toScriptValue(KAboutData::applicationData()))},
        {QStringLiteral("smokeTest"), parser.isSet(smokeTestOption)},
        {QStringLiteral("benchmark"), benchmark},
        {QStringLiteral("benchmarkLanes"), parser.isSet(benchmarkLanesOption)},
        {QStringLiteral("screenshotDir"), screenshotDir},
        {QStringLiteral("testScript"), parser.isSet(testScriptOption)
                                           ? QUrl::fromLocalFile(QDir().absoluteFilePath(parser.value(testScriptOption)))
                                           : QUrl()},
    });
    // What Paste takes follows the system clipboard: another Kadence
    // window's copy arrives, and anything else copied elsewhere ends ours.
    const auto tellClipboard = [] {
        const QString type = QString::fromStdString(std::string(clipboardMimeType()));
        const QMimeData *data = QGuiApplication::clipboard()->mimeData();
        const bool ours = data && data->hasFormat(type);
        const QByteArray text = ours ? data->data(type) : QByteArray();
        systemClipboardChanged(ours, rust::Slice<const uint8_t>(
            reinterpret_cast<const uint8_t *>(text.constData()), static_cast<size_t>(text.size())));
    };
    QObject::connect(QGuiApplication::clipboard(), &QClipboard::dataChanged, &app, tellClipboard);
    tellClipboard();

    engine.loadFromModule("io.github.octodillo.daw", "Main");
    if (engine.rootObjects().isEmpty()) {
        return 1;
    }
    return QApplication::exec();
}

bool saveWindowScreenshot(rust::Str title, rust::Str path)
{
    const QString wanted = toQString(title);
    const auto windows = QGuiApplication::topLevelWindows();
    for (QWindow *window : windows) {
        auto *quickWindow = qobject_cast<QQuickWindow *>(window);
        if (quickWindow && quickWindow->isVisible() && quickWindow->title() == wanted) {
            return quickWindow->grabWindow().save(toQString(path));
        }
    }
    qWarning("no visible window titled %s", qPrintable(wanted));
    return false;
}

void setClipboard(rust::Str mime, rust::Str text)
{
    auto *data = new QMimeData;
    data->setData(toQString(mime), QByteArray(text.data(), static_cast<qsizetype>(text.size())));
    // The clipboard takes the data over.
    QGuiApplication::clipboard()->setMimeData(data);
}

rust::String configRead(rust::Str group, rust::Str key)
{
    const KConfigGroup cg(KSharedConfig::openConfig(), toQString(group));
    return rust::String(cg.readEntry(toQString(key).toUtf8().constData(), QString()).toStdString());
}

void configWrite(rust::Str group, rust::Str key, rust::Str value)
{
    KConfigGroup cg(KSharedConfig::openConfig(), toQString(group));
    cg.writeEntry(toQString(key).toUtf8().constData(), toQString(value));
}

void configSync()
{
    KSharedConfig::openConfig()->sync();
}

} // namespace kadence
