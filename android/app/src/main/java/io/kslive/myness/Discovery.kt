package io.kslive.myness


import android.content.Context
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import java.net.Inet4Address

/** Bonjour lookup while the library is visible. An advertisement never grants trust. */
@Suppress("DEPRECATION")
class Discovery(
    private val context: Context,
    private val changed: (Map<String, Endpoint>, String?) -> Unit,
) {
    private val nsd = context.getSystemService(NsdManager::class.java)
    private val connections = context.getSystemService(ConnectivityManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private var running = false
    private var epoch = 0
    private var listener: NsdManager.DiscoveryListener? = null
    private var networkCallback: ConnectivityManager.NetworkCallback? = null
    private var lock: WifiManager.MulticastLock? = null
    private val services = mutableMapOf<String,NsdServiceInfo>()
    private val found = linkedMapOf<String,Endpoint>()
    private val queue = linkedSetOf<String>()
    private var resolving = false
    private var pendingRequest = 0
    private var fallback: LocalQuery? = null
    private val saved = linkedMapOf<String,Endpoint>()
    private val temporary = linkedMapOf<String,Endpoint>()
    private var nsdError: String? = null
    private var denied = false
    private var alternateType = false
    private var hasNetwork = false

    fun remember(e:Endpoint) { saved[e.id] = e }
    fun forget(id:String) { saved.remove(id); temporary.remove(id) }
    fun importCode(raw:String):String? {
        if (denied || !running) return "Сначала разреши доступ к локальной сети."
        val values = parseBridgeCode(raw) ?: return "Вставь код подключения Myness целиком."
        val links = connections.localLinks()
        val nearby = values.filter { onLan(it, links) }
        if (nearby.isEmpty()) return "Эти Маки в другой подсети. Подключи планшет к тому же Wi-Fi."
        nearby.forEach { temporary[it.id] = it }
        notifyList()
        return null
    }
    private fun onLan(endpoint:Endpoint, links: List<LocalLink>):Boolean {
        // Only numeric addresses parsed by parseBridgeCode or an NSD Inet4Address.
        if (!endpoint.host.matches(Regex("[0-9.]{7,15}"))) return false
        val addr = runCatching { java.net.InetAddress.getByName(endpoint.host) }.getOrNull() as? Inet4Address ?: return false
        return links.any { it.contains(addr) }
    }

    fun start() {
        if (running) return
        running = true
        lock = runCatching {
            context.getSystemService(WifiManager::class.java)?.createMulticastLock("MynessDiscovery")
                ?.apply { setReferenceCounted(false); acquire() }
        }.getOrNull()
        val req = NetworkRequest.Builder().addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
            .addTransportType(NetworkCapabilities.TRANSPORT_ETHERNET).build()
        val callback = object : ConnectivityManager.NetworkCallback() {
            private val addresses = mutableMapOf<Network,String>()
            override fun onLinkPropertiesChanged(network: Network, lp: LinkProperties) {
                val value = lp.linkAddresses.joinToString()
                val old = addresses.put(network,value)
                if ((old != null || !hasNetwork) && old != value && networkCallback === this) scheduleScan(420)
            }
            override fun onLost(network: Network) {
                addresses.remove(network)
                if (networkCallback === this) scheduleScan(180)
            }
        }
        runCatching { connections.registerNetworkCallback(req, callback, main); networkCallback = callback }
        scan()
    }
    private val rescan = Runnable { if (running) scan() }
    private fun scheduleScan(ms: Long) {
        main.removeCallbacks(rescan)
        main.postDelayed(rescan,ms)
    }
    fun refresh() { if (running) scan() }
    private fun reset() {
        epoch++
        pendingRequest++
        fallback?.close()
        fallback = null
        main.removeCallbacksAndMessages(null)
        listener?.let { runCatching { nsd.stopServiceDiscovery(it) } }
        listener = null
        services.clear()
        queue.clear()
        found.clear()
        resolving = false
    }
    fun stop() {
        running = false
        temporary.clear()
        reset()
        networkCallback?.let { runCatching { connections.unregisterNetworkCallback(it) } }
        networkCallback = null
        lock?.let { runCatching { if (it.isHeld) it.release() } }
        lock = null
    }
    private fun notifyList() {
        val links = connections.localLinks()
        val available = if (denied) emptyMap() else
            (saved + temporary + found).filterValues { onLan(it,links) }
        changed(available, when {
            denied -> nsdError
            links.isEmpty() -> "Подключись к Wi-Fi, к которому подключён Mac."
            else -> nsdError
        })
    }

    private fun backup(pass:Int) {
        if (!running || epoch != pass || denied) return
        val links = connections.localLinks()
        fallback?.close()
        fallback = LocalQuery { extra ->
            main.post {
                if (epoch == pass && running && !denied) {
                    var dirty=false
                    for (e in extra) if (found.size<64 && found.putIfAbsent(e.id,e) == null) dirty=true
                    if (dirty) notifyList()
                }
            }
        }.also { it.start(links) }
    }

    private fun backupIfNeeded(pass:Int) {
        if (!running || epoch != pass || denied) return
        if (found.isEmpty() || saved.keys.any { it !in found }) backup(pass)
        main.postDelayed({ backupIfNeeded(pass) },18_000L)
    }
    private fun scan() {
        reset()
        val pass = epoch
        denied = false
        nsdError = null
        hasNetwork = connections.localLinks().isNotEmpty()
        notifyList()
        val watcher = object : NsdManager.DiscoveryListener {
            private fun current(action: () -> Unit) { main.post { if (pass == epoch && running) action() } }
            override fun onDiscoveryStarted(type: String) {}
            override fun onDiscoveryStopped(type: String) = current { scheduleScan(800) }
            override fun onStopDiscoveryFailed(type: String, error: Int) {}
            override fun onStartDiscoveryFailed(type: String, error: Int) = current {
                denied = error == NsdManager.FAILURE_PERMISSION_DENIED
                nsdError = when(error) {
                    NsdManager.FAILURE_PERMISSION_DENIED -> "Android запретил поиск. Проверь разрешение на локальную сеть в настройках Myness."
                    NsdManager.FAILURE_BAD_PARAMETERS -> "Android отклонил запрос поиска. Проверяю Bonjour…"
                    NsdManager.FAILURE_MAX_LIMIT -> "Служба поиска занята. Проверяю Bonjour…"
                    else -> "Системный поиск недоступен (код $error). Проверяю Bonjour…"
                }
                listener = null
                if (denied) fallback?.close()
                notifyList()
                if (!denied) {
                    if (error == NsdManager.FAILURE_BAD_PARAMETERS) alternateType = !alternateType
                    backup(pass)
                    scheduleScan(12_000)
                }
            }
            override fun onServiceFound(info: NsdServiceInfo) = current {
                val id = parseService(info.serviceName)?.first ?: return@current
                if (services.size >= 64 && id !in services) return@current
                services[id] = info
                queue.add(id)
                resolveNext(pass)
            }
            override fun onServiceLost(info: NsdServiceInfo) = current {
                val id = parseService(info.serviceName)?.first ?: return@current
                if (Build.VERSION.SDK_INT >= 33 && services[id]?.network != info.network) return@current
                services.remove(id)
                queue.remove(id)
                if (found.remove(id) != null) notifyList()
            }
        }
        listener = watcher
        try {
            val type = if (alternateType) "_myness._tcp." else "_myness._tcp"
            nsd.discoverServices(type, NsdManager.PROTOCOL_DNS_SD, watcher)
            main.postDelayed({ backupIfNeeded(pass) },2200)
            repeatResolve(pass)
        } catch (_: SecurityException) {
            denied = true
            nsdError = "Android запретил доступ к локальной сети. Проверь разрешения Myness."
            notifyList()
        } catch (_: RuntimeException) {
            nsdError = "Системный поиск недоступен. Проверяю Bonjour…"
            notifyList()
            backup(pass)
            scheduleScan(12_000)
        }
    }
    private fun repeatResolve(pass: Int) {
        main.postDelayed({
            if (pass == epoch && running) {
                queue.addAll(services.keys)
                resolveNext(pass)
                repeatResolve(pass)
            }
        }, 15_000)
    }
    // Older Android versions permit only one outstanding resolveService request.
    private fun resolveNext(pass: Int) {
        if (resolving || epoch != pass || !running || queue.isEmpty()) return
        val id = queue.first()
        queue.remove(id)
        val info = services[id] ?: return resolveNext(pass)
        val token = ++pendingRequest
        resolving = true
        fun finish(result: NsdServiceInfo?) {
            main.post {
                if (pass != epoch || token != pendingRequest || !resolving) return@post
                resolving = false
                if (services[id] === info) {
                    val endpoint = result?.let { runCatching { resolve(it) }.getOrNull() }
                    if (endpoint != null && id == endpoint.id) {
                        if (found.put(id,endpoint) != endpoint) notifyList()
                    } else if (result == null && id !in found) {
                        main.postDelayed({
                            if (pass == epoch && services[id] === info) {
                                queue.add(id)
                                resolveNext(pass)
                            }
                        }, 2300)
                    }
                }
                resolveNext(pass)
            }
        }
        try {
            nsd.resolveService(info, object : NsdManager.ResolveListener {
                override fun onResolveFailed(service: NsdServiceInfo, error: Int) = finish(null)
                override fun onServiceResolved(service: NsdServiceInfo) = finish(service)
            })
            main.postDelayed({ if (pendingRequest == token && resolving) finish(null) }, 8000)
        } catch (_: RuntimeException) { finish(null) }
    }
    private fun resolve(info: NsdServiceInfo): Endpoint? {
        val (id, model) = parseService(info.serviceName) ?: return null
        if (info.port !in 1..65535) return null
        val addresses = if (Build.VERSION.SDK_INT >= 34) info.hostAddresses else listOfNotNull(info.host)
        val network = if (Build.VERSION.SDK_INT >= 33) info.network else null
        val links = (network?.let { listOf(it) } ?: connections.allNetworks.toList()).flatMap { n ->
            val caps = connections.getNetworkCapabilities(n)
            if (caps != null && (caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) ||
                    caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)))
                connections.getLinkProperties(n)?.linkAddresses.orEmpty() else emptyList()
        }
        val host = addresses.filterIsInstance<Inet4Address>().firstOrNull { address ->
            links.any { onLink(address.address,it.address.address,it.prefixLength) }
        }?.hostAddress ?: return null
        return Endpoint(id,model,host,info.port)
    }
}
