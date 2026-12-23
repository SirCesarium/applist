import QtQuick
import org.kde.kirigami as Kirigami

Kirigami.ApplicationWindow {
    title: "Hello World"
    visible: true
    width: 400
    height: 240

    pageStack.initialPage: Kirigami.Page {
        Kirigami.Heading {
            anchors.centerIn: parent
            level: 1
            text: "Hello World"
        }
    }
}
