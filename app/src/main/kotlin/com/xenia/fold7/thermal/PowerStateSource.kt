package com.xenia.fold7.thermal

import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import android.content.BroadcastReceiver

/** Charging state via standard battery APIs only (FR-THM-8). */
interface PowerStateSource {
    fun isCharging(): Flow<Boolean>
}

class BatteryPowerStateSource(private val context: Context) : PowerStateSource {
    override fun isCharging(): Flow<Boolean> = callbackFlow {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(c: Context, intent: Intent) {
                trySend(intent.chargingFlag())
            }
        }
        // ACTION_BATTERY_CHANGED is sticky: registering returns the current state, no permission needed.
        val sticky = context.registerReceiver(receiver, IntentFilter(Intent.ACTION_BATTERY_CHANGED), Context.RECEIVER_NOT_EXPORTED)
        trySend(sticky?.chargingFlag() ?: false)
        awaitClose { context.unregisterReceiver(receiver) }
    }.distinctUntilChanged()

    private fun Intent.chargingFlag(): Boolean {
        val plugged = getIntExtra(BatteryManager.EXTRA_PLUGGED, 0)
        return plugged != 0
    }
}
