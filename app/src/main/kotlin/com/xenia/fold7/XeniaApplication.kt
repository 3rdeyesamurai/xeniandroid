package com.xenia.fold7

import android.app.Application

class XeniaApplication : Application() {
    val container: AppContainer by lazy { AppContainer(this) }
}
