plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

val releaseVersion = providers.environmentVariable("INTERCOM_VERSION").orElse("1.2").get()
val releaseParts = Regex("^([1-9][0-9]?)\\.(0|[1-9][0-9]{0,2})$").matchEntire(releaseVersion)
    ?: error("INTERCOM_VERSION must use the format 1.2")
val releaseCode = releaseParts.groupValues[1].toInt() * 1000 + releaseParts.groupValues[2].toInt()
require(releaseCode <= 65535) { "INTERCOM_VERSION exceeds the 16-bit version code limit" }

android {
    namespace = "jp.intercommonitor.camera"
    compileSdk = 35
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    defaultConfig {
        applicationId = "jp.intercommonitor.camera"
        minSdk = 28
        targetSdk = 35
        versionCode = releaseCode
        versionName = releaseVersion
    }
    val storePath = System.getenv("INTERCOM_KEYSTORE")
    if (!storePath.isNullOrBlank()) {
        signingConfigs {
            create("releaseKey") {
                storeFile = file(storePath)
                storePassword = System.getenv("INTERCOM_STORE_PASSWORD")
                keyAlias = System.getenv("INTERCOM_KEY_ALIAS")
                keyPassword = System.getenv("INTERCOM_KEY_PASSWORD")
            }
        }
        buildTypes.getByName("release").signingConfig = signingConfigs.getByName("releaseKey")
    }
}

dependencies {
    implementation("androidx.core:core:1.15.0")
    testImplementation("junit:junit:4.13.2")
}
