plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

apply(from = rootProject.file("android-app.gradle"))

android {
    namespace = "jp.intercommonitor.camera"
    defaultConfig {
        applicationId = "jp.intercommonitor.camera"
    }
}
