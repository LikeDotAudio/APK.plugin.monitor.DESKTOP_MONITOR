#!/usr/bin/env python3
# Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
# MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
"""
📡 APK:BareMetal Linux Desktop System Monitor Probe (linux_desktop_monitor.py)
-------------------------------------------------------------------------------
Author: Anthony P. Kuzub (i @ Like . audio)
Location: APK:BareMetal/Monitor Probes/Linux Desktop Monitor/linux_desktop_monitor.py

Bare-metal reporting probe for Linux Desktops. Collects comprehensive system telemetry
(CPU, RAM, Disks, Network, Processes, Temperatures, Uptime) and publishes formatted
JSON metrics to the APK.audio MQTT Bus.

Two config files, and the order is not guessable from either of them:

    <node>/Storage:MQTT/config.ini    read FIRST   (master, tree-wide)
    ./config.ini                      read SECOND  (local, WINS)

configparser.read() overlays, so a key set in both takes the LOCAL value and a
key set only in the master survives. Editing the master and seeing no change
means the local file also sets that key -- there is no warning for it, and
load_configurations() is the only place that says so.

It hard-fails on a missing psutil or paho-mqtt with sys.exit(1). That is
deliberate: a telemetry probe that starts and silently reports nothing is worse
than one that refuses to start.
"""

import os
import sys
import time
import json
import socket
import platform
import argparse
import configparser
from datetime import datetime

try:
    import psutil
except ImportError:
    print("❌ Error: 'psutil' module is required. Install it using: pip install psutil")
    sys.exit(1)

try:
    import paho.mqtt.client as mqtt
except ImportError:
    print("❌ Error: 'paho-mqtt' module is required. Install it using: pip install paho-mqtt")
    sys.exit(1)

# Default Constants & Configurations
SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
NODE_ROOT = os.path.normpath(os.path.join(SCRIPT_DIR, "..", ".."))
LOCAL_CONFIG = os.path.join(SCRIPT_DIR, "config.ini")

# THE MASTER'S DIRECTORY IS A LIST OF SPELLINGS, NOT A LITERAL. `MQTT Data base`
# became `Storage:MQTT` on 2026-09-04 and this constant went on naming the old
# one, so the master overlay described above was read by nobody for three days
# and nothing said so: `configparser.read()` skips a file it cannot open, and
# every key the master sets is repeated as a `fallback=` below. Newest name
# first; the last is returned when neither is on disk so the warning has a path
# to name. Same list, same order, as `Protocol-RS232/SERIAL.py`.
EXCHANGE_DIRECTORIES = ("Storage:MQTT", "MQTT Data base")


def _master_config():
    for name in EXCHANGE_DIRECTORIES:
        candidate = os.path.join(NODE_ROOT, name, "config.ini")
        if os.path.isfile(candidate):
            return candidate
    return os.path.join(NODE_ROOT, EXCHANGE_DIRECTORIES[0], "config.ini")


MASTER_CONFIG = _master_config()

def load_configurations():
    config = configparser.ConfigParser()
    # Missing master: warn, do not exit. This probe hard-fails on a missing
    # dependency because it then cannot report at all; a missing tree-wide
    # overlay only means it reports using the local file and the fallbacks, and
    # the operator needs to be told which of those happened.
    read = config.read([MASTER_CONFIG, LOCAL_CONFIG])
    if MASTER_CONFIG not in read:
        print("⚠️  master config not read: %s — using local + fallbacks" % MASTER_CONFIG,
              file=sys.stderr)
    return config

element_configuration = load_configurations()


# WHICH VALUES CAME OUT OF A FILE, AND WHICH OUT OF THIS SOURCE FILE.
#
# The warning above catches a master that is missing outright. It does not catch
# the case that actually cost three days: a master resolved to the wrong path,
# skipped in silence, and every value still CORRECT because the same value is
# written twice — once in the ini and once as the `fallback=` on the line that
# reads it. Equal duplicates are not a safety net; they are what makes a broken
# read indistinguishable from a working one (PLAN-704.01, PLAN-746.01).
#
# The fallbacks STAY — a probe deployed on its own, with no tree around it, must
# still run — and the duplication is made VISIBLE instead. `_setting()` returns
# exactly what the bare `fallback=` call returned; it only records that nothing
# on disk supplied the value. Scoped to the sections the master ini declares,
# so `[probe]`, which is this file's own, is not reported as missing a master
# that never had an opinion about it. Same shape as `Protocol-RS232/SERIAL.py`.
_MASTER_SECTIONS = ("mqtt", "topics", "database")
_FROM_FALLBACK = []


def _setting(getter, section, option, fallback):
    """One config value, plus a note when no file supplied it."""
    if section in _MASTER_SECTIONS and not element_configuration.has_option(section, option):
        _FROM_FALLBACK.append("%s.%s" % (section, option))
    return getter(section, option, fallback=fallback)


def report_configuration_provenance():
    """Name the master-owned keys that no file supplied. Silent when none."""
    if not _FROM_FALLBACK:
        return
    print("⚠️  %d master-owned setting(s) came from a built-in fallback, not from "
          "%s or %s: %s" % (len(_FROM_FALLBACK), MASTER_CONFIG, LOCAL_CONFIG,
                            ", ".join(_FROM_FALLBACK)), file=sys.stderr)


DEFAULT_BROKER_HOST = _setting(element_configuration.get, "mqtt", "host", "127.0.0.1")
DEFAULT_BROKER_PORT = _setting(element_configuration.getint, "mqtt", "tcp_port", 1883)
DEFAULT_INTERVAL = _setting(element_configuration.getint, "probe", "interval", 5)
DEFAULT_TOPIC_BASE = _setting(element_configuration.get, "topics", "baremetal_base", "APK.audio/System/BareMetal")

# 🔒 No public fallback. This probe publishes this bench's host name, CPU, RAM, disk and network telemetry,
# and it used to walk on to test.mosquitto.org, broker.hivemq.com and
# broker.emqx.io when the local mosquitto was merely DOWN - onto an
# unauthenticated broker anyone may also publish into. The ordering was never
# this file's defect: the configured broker and the loopback were already ahead
# of them (PLAN-06.01 fixed `MQTT Data base/config.ini` to say 127.0.0.1). The
# TAIL was. A fallback to a public broker turns a local outage into a disclosure
# at exactly the moment nobody is watching, which is why mqtt_agent.py dropped
# its public entries outright and why this probe now does too.
#
# The candidate list lives in `APK:BareMetal/mqtt_broker_discovery.py`, shared
# with rust.py and the other probe, because three copies of one constant had
# already drifted as a class. This caller passes no `allow_public`, so
# APK_ALLOW_PUBLIC_BROKERS cannot put a telemetry probe on a public bus - the
# opt-in is a decision rust.py may take and this file may not. See PLAN-101.01.
# `Baremetal:Manager/` holds the shared list, two directories up and then
# into the module folder. It sat at the node root until 2026-09-04.
# That is the image's spelling (`/opt/apk/BareMetal/Monitor Probes/<probe>`).
# In a checkout this probe is `APK:plugin:DESKTOP_MONITOR/SRC` since
# 2026-09-17, so two up is `POD:APK/` and the list is in `APK:BareMetal/SRC/`.
for _manager in (
        os.path.join(SCRIPT_DIR, "..", "..", "APK:BareMetal", "SRC",
                     "Baremetal:Manager"),
        os.path.join(SCRIPT_DIR, "..", "..", "Baremetal:Manager")):
    if os.path.isdir(_manager):
        sys.path.insert(0, os.path.abspath(_manager))
import mqtt_broker_discovery
# `incoming/api` — the shared self-description every plugin publishes, so this
# probe appears in `GET /plugins` on the node beside the twenty-three Rust ones.
# SAME DIRECTORY AS mqtt_broker_discovery, so the sys.path entry above is the
# only one either import needs. A probe that cannot find it still runs: the API
# is commentary, and losing it must not cost the telemetry this probe exists for.
try:
    import apk_plugin_api
except ImportError:                                     # pragma: no cover
    apk_plugin_api = None


def broker_candidates():
    """Configured broker, then loopback. No public fallback, by design."""
    return mqtt_broker_discovery.candidates(
        configured=(DEFAULT_BROKER_HOST, DEFAULT_BROKER_PORT)
    )


class LinuxDesktopMonitorProbe:
    def __init__(self, broker=None, port=None, interval=5, topic_base=None, client_id=None):
        self.hostname = socket.gethostname()
        self.broker = broker
        self.port = port
        self.interval = interval
        self.topic_base = topic_base or DEFAULT_TOPIC_BASE
        self.client_id = client_id or f"APK_LinuxDesktopMonitor_{self.hostname}"
        # THE TOKEN IS THE BUS SPELLING, not the class name: `GET /plugins/
        # desktop_monitor` and the `[section]` a config.ini would use are the
        # same word, which is the rule every Rust plugin's `token` follows.
        # The config reported is the one this probe is RUNNING on — the overlay
        # already resolved, not the file on disk — because which of the two
        # config.ini files won is exactly the question the field answers.
        self.api = apk_plugin_api.PluginApi(
            "desktop_monitor",
            config={"monitor": {"interval_s": interval, "topic_base": self.topic_base}},
            config_source=LOCAL_CONFIG,
            broker_host=broker or "",
            broker_port=port or 0,
        ) if apk_plugin_api else None
        
        self.probe_topic = f"{self.topic_base}/MonitorProbes/LinuxDesktop/{self.hostname}"
        self.telemetry_topic = f"{self.probe_topic}/telemetry"
        self.status_topic = f"{self.probe_topic}/status"
        self.control_topic = f"{self.probe_topic}/control"
        
        self.client = None
        self.running = True
        # Stamped once, just before `will_set` in `run`, because the Will is
        # composed BEFORE `client.connect` and this is the only moment all
        # three writers of the status topic can agree on. See `status_payload`.
        self.connected_at = None
        self.last_net_io = psutil.net_io_counters()
        self.last_disk_io = psutil.disk_io_counters()
        self.last_time = time.time()

    def discover_broker(self):
        """Scans candidate brokers to find an active MQTT server."""
        if self.broker:
            candidates = [(self.broker, self.port or 1883, "User Specified Broker")]
        else:
            candidates = broker_candidates()

        print(f"🔍 [Linux Desktop Monitor] Searching for an active MQTT broker...")
        for host, port, label in candidates:
            print(f"   • Testing {label} ({host}:{port})...", end=" ")
            try:
                sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
                sock.settimeout(2.0)
                result = sock.connect_ex((host, port))
                sock.close()
                if result == 0:
                    print("✅ CONNECTED!")
                    return host, port
                else:
                    print("❌ Unreachable")
            except Exception as e:
                print(f"❌ Failed ({e})")

        print("⚠️ No remote broker reachable. Defaulting to 127.0.0.1:1883...")
        return "127.0.0.1", 1883

    def get_system_telemetry(self):
        """Collects comprehensive Linux Desktop hardware & OS stats."""
        now = time.time()
        time_delta = max(now - self.last_time, 0.001)
        self.last_time = now

        # CPU Telemetry
        cpu_usage_percent = psutil.cpu_percent(interval=None)
        cpu_per_core = psutil.cpu_percent(interval=None, percpu=True)
        try:
            load_1, load_5, load_15 = os.getloadavg()
        except (AttributeError, OSError):
            load_1, load_5, load_15 = (0.0, 0.0, 0.0)

        cpu_freq = {}
        try:
            freq = psutil.cpu_freq()
            if freq:
                cpu_freq = {
                    "current_mhz": round(freq.current, 2),
                    "min_mhz": round(freq.min, 2),
                    "max_mhz": round(freq.max, 2)
                }
        except Exception:
            pass

        # CPU Temperatures
        temperatures = {}
        try:
            temps = psutil.sensors_temperatures()
            if temps:
                for sensor_name, entries in temps.items():
                    for entry in entries:
                        label = entry.label or sensor_name
                        temperatures[label] = round(entry.current, 1)
        except Exception:
            pass

        # Memory Telemetry
        memory = psutil.virtual_memory()
        memory_stats = {
            "total_mb": round(memory.total / (1024 * 1024), 2),
            "available_mb": round(memory.available / (1024 * 1024), 2),
            "used_mb": round(memory.used / (1024 * 1024), 2),
            "percent": memory.percent
        }

        swap = psutil.swap_memory()
        swap_stats = {
            "total_mb": round(swap.total / (1024 * 1024), 2),
            "used_mb": round(swap.used / (1024 * 1024), 2),
            "percent": swap.percent
        }

        # Disk Telemetry
        disk_partitions = []
        for part in psutil.disk_partitions(all=False):
            if os.name == 'nt' or part.fstype in ('ext4', 'ext3', 'xfs', 'btrfs', 'zfs', 'apfs', 'ntfs'):
                try:
                    usage = psutil.disk_usage(part.mountpoint)
                    disk_partitions.append({
                        "device": part.device,
                        "mountpoint": part.mountpoint,
                        "fstype": part.fstype,
                        "total_gb": round(usage.total / (1024**3), 2),
                        "used_gb": round(usage.used / (1024**3), 2),
                        "free_gb": round(usage.free / (1024**3), 2),
                        "percent": usage.percent
                    })
                except PermissionError:
                    continue

        current_disk_io = psutil.disk_io_counters()
        disk_rate = {"read_bytes_sec": 0, "write_bytes_sec": 0}
        if current_disk_io and self.last_disk_io:
            disk_rate["read_bytes_sec"] = round((current_disk_io.read_bytes - self.last_disk_io.read_bytes) / time_delta, 2)
            disk_rate["write_bytes_sec"] = round((current_disk_io.write_bytes - self.last_disk_io.write_bytes) / time_delta, 2)
        self.last_disk_io = current_disk_io

        # Network Telemetry
        net_interfaces = {}
        for iface_name, addrs in psutil.net_if_addrs().items():
            ip_list = []
            for addr in addrs:
                if addr.family == socket.AF_INET:
                    ip_list.append(addr.address)
            if ip_list:
                net_interfaces[iface_name] = ip_list

        current_net_io = psutil.net_io_counters()
        net_rate = {"rx_bytes_sec": 0, "tx_bytes_sec": 0}
        if current_net_io and self.last_net_io:
            net_rate["rx_bytes_sec"] = round((current_net_io.bytes_recv - self.last_net_io.bytes_recv) / time_delta, 2)
            net_rate["tx_bytes_sec"] = round((current_net_io.bytes_sent - self.last_net_io.bytes_sent) / time_delta, 2)
        self.last_net_io = current_net_io

        # Process Summary
        processes_count = len(psutil.pids())
        boot_time = psutil.boot_time()
        uptime_seconds = round(now - boot_time, 2)

        payload = {
            "timestamp": datetime.now().isoformat(),
            "hostname": self.hostname,
            "os": {
                "system": platform.system(),
                "release": platform.release(),
                "architecture": platform.machine(),
                "python_version": platform.python_version(),
                "uptime_sec": uptime_seconds
            },
            "cpu": {
                "overall_percent": cpu_usage_percent,
                "cores_percent": cpu_per_core,
                "core_count": psutil.cpu_count(logical=True),
                "physical_cores": psutil.cpu_count(logical=False),
                "load_avg": {"1m": load_1, "5m": load_5, "15m": load_15},
                "frequency": cpu_freq,
                "temperatures": temperatures
            },
            "memory": memory_stats,
            "swap": swap_stats,
            "storage": {
                "partitions": disk_partitions,
                "io_rate": disk_rate
            },
            "network": {
                "interfaces": net_interfaces,
                "io_rate": net_rate
            },
            "processes": {
                "total_count": processes_count
            }
        }
        return payload

    def status_payload(self, status, at=None, reason=None):
        """The one status document, in one shape, for all THREE of its writers.

        THIS BUILDER IS ALSO THE WILL. `on_connect` sends it live, the
        `finally` in `run` sends it on a clean exit, and the `will_set` in
        `run` hands the broker a copy at CONNECT to be fired when this
        connection dies. Three hand-written dicts on one retained topic is
        what this replaced, and they did not agree: only the `online` one
        carried `probe`, so the instant the probe died the retained topic
        forgot which probe had been there.

        `at` IS THE ONLY KEY THAT CANNOT BE SHARED, which is why it is passed
        in rather than stamped here. A live status and a graceful goodbye are
        each stamped as they are written, and both stamps are truthful. A Will
        is composed ONCE, before `client.connect`, and fired by the broker
        arbitrarily later, so it gets no `at` at all -- it is omitted rather
        than set null, because a key present-but-empty reads as a key that
        failed rather than as one that does not apply. PLAN-852.01 is the
        ruling; PLAN-1012.01 applied it here.

        WHAT THIS KEY USED TO BE CALLED is the reason that ruling matters.
        Until PLAN-1012.01 the Will stamped `disconnected_at`, and measured on
        a private broker the value came back 0.8 MILLISECONDS BEFORE the
        `connected_at` of the very connection whose death it was reporting --
        a document announcing a disconnection that predates its own connect.
        On a bench that runs for a fortnight the error is a fortnight, and
        unlike a bare `at` the key name actively instructed the reader to
        believe it. A consumer that wants a time of death has `at` on the
        graceful document and, for a Will, nothing -- which is correct, because
        nothing is what this probe knows.
        """
        payload = {
            "status": status,
            "hostname": self.hostname,
            # On EVERY document now, including the two offline ones. A
            # subscriber arriving at a dead bench can still tell which probe
            # stopped; before this it could only tell that something had.
            "probe": "Linux Desktop Monitor",
            # When this connection began. Truthful on all three writers
            # because it is stamped once, before CONNECT, and never restamped.
            "connected_at": self.connected_at,
        }
        # WHY THE WILL'S REASON IS NOT "unexpected". A Will fires on every
        # ungraceful end of the socket -- a crash, a pulled cable, a `kill -9`
        # an operator meant -- and this process is not running when it is
        # sent, so "unexpected" is an assertion the code is in no position to
        # make. `connection_lost` is the whole of what the broker observed.
        if reason is not None:
            payload["reason"] = reason
        if at is not None:
            payload["at"] = at
        return payload

    def on_connect(self, client, userdata, flags, rc, properties=None):
        reason_code = rc.value if hasattr(rc, "value") else rc
        if reason_code == 0:
            print(f"⚡ Connected to MQTT Broker successfully.")
            online_payload = json.dumps(
                self.status_payload("online", at=datetime.now().isoformat()))
            self.client.publish(self.status_topic, online_payload, qos=1, retain=True)
            print(f"📡 Published status -> {self.status_topic}")

            self.client.subscribe(self.control_topic)
            print(f"📥 Subscribed control -> {self.control_topic}")

            # ON EVERY CONNECT, NOT ONCE, for the two reasons the Rust runner
            # gives at the same place: a broker that lost its retained store has
            # lost the description too, and a subscription does not survive a
            # reconnect with a clean session.
            if self.api:
                self.api.broker_host = self.broker or self.api.broker_host
                self.api.broker_port = self.port or self.api.broker_port
                self.api.attach(self.client)
                self.api.publish(self.client, **self.api_fields())
                print(f"📡 Published API -> {apk_plugin_api.api_topic(self.api.token)}")
        else:
            print(f"❌ Connection failed with code {rc}")

    def api_fields(self) -> dict:
        """The live half of the description, gathered where the probe knows it."""
        return {"agents": ["telemetry"], "presence_online": 0}

    def on_message(self, client, userdata, message):
        # BEFORE THE JSON PARSE. `api_get` is a press, not a document — its
        # payload is `1` — so letting it fall through to the control vocabulary
        # would log a parse warning on every refresh.
        if self.api and self.api.handle(message, **self.api_fields()):
            return
        try:
            payload = json.loads(message.payload.decode('utf-8'))
            print(f"📩 Control message received on [{message.topic}]: {payload}")
            
            command = payload.get("command") or payload.get("action")
            if command == "refresh" or command == "ping":
                self.publish_telemetry()
            elif command == "set_interval":
                new_interval = int(payload.get("value", self.interval))
                self.interval = max(1, new_interval)
                print(f"⏱️ Telemetry interval updated to {self.interval}s")
        except Exception as e:
            print(f"⚠️ Error parsing control payload: {e}")

    def publish_telemetry(self):
        telemetry_data = self.get_system_telemetry()
        json_payload = json.dumps(telemetry_data, indent=2)
        self.client.publish(self.telemetry_topic, json_payload, qos=1)
        print(f"📊 [{datetime.now().strftime('%H:%M:%S')}] Telemetry published to '{self.telemetry_topic}' (CPU: {telemetry_data['cpu']['overall_percent']}%, RAM: {telemetry_data['memory']['percent']}%)")

    def run(self, run_once=False):
        host, port = self.discover_broker()
        print(f"🚀 Initializing MQTT Client: {self.client_id}")

        if hasattr(mqtt, "CallbackAPIVersion"):
            self.client = mqtt.Client(mqtt.CallbackAPIVersion.VERSION2, client_id=self.client_id)
        else:
            self.client = mqtt.Client(client_id=self.client_id)
        
        # THE WILL IS THE STATUS WITH `status` FLIPPED, built by the same
        # `status_payload` the other two writers use, and it carries NO `at`.
        # It was four hand-written keys until PLAN-1012.01, one of which was
        # `disconnected_at` stamped right here -- before the `connect` below,
        # and therefore before the connection whose death it claimed to time.
        #
        # `self.connected_at` is stamped on the line above the Will rather
        # than in `on_connect`, because the Will has to carry it and the Will
        # is composed first. paho reads a Will only before CONNECT, so there
        # is no re-arming this on the live session.
        self.connected_at = datetime.now().isoformat()
        lwt_payload = json.dumps(
            self.status_payload("offline", reason="connection_lost"))
        self.client.will_set(self.status_topic, lwt_payload, qos=1, retain=True)

        self.client.on_connect = self.on_connect
        self.client.on_message = self.on_message

        try:
            self.client.connect(host, port, keepalive=60)
            self.client.loop_start()

            if run_once:
                time.sleep(1.0)
                self.publish_telemetry()
                time.sleep(0.5)
                self.client.loop_stop()
                return

            print(f"🔄 Reporting telemetry every {self.interval} seconds... (Press Ctrl+C to stop)")
            while self.running:
                self.publish_telemetry()
                time.sleep(self.interval)

        except KeyboardInterrupt:
            print("\n🛑 Stopping Linux Desktop Monitor Probe...")
        except Exception as e:
            print(f"❌ Monitor probe error: {e}")
        finally:
            if self.client:
                # THE ONE OFFLINE DOCUMENT THAT CAN BE STAMPED. This runs at
                # the actual moment of shutdown, so `at` here is a truthful
                # time of death -- which is exactly why the Will above gets
                # none. Same key, same builder, and the difference between the
                # two documents is now the difference between a producer that
                # knew it was leaving and one that did not.
                offline_payload = json.dumps(
                    self.status_payload("offline",
                                        at=datetime.now().isoformat(),
                                        reason="graceful_shutdown"))
                self.client.publish(self.status_topic, offline_payload, qos=1, retain=True)
                self.client.loop_stop()
                self.client.disconnect()
            print("👋 Probe shut down cleanly.")

def main():
    report_configuration_provenance()
    parser = argparse.ArgumentParser(description="APK BareMetal Linux Desktop Monitor Probe")
    parser.add_argument("--broker", type=str, help="MQTT Broker hostname or IP")
    parser.add_argument("--port", type=int, help="MQTT Broker TCP port")
    parser.add_argument("--interval", type=int, default=DEFAULT_INTERVAL, help="Telemetry reporting interval in seconds")
    parser.add_argument("--topic-base", type=str, default=DEFAULT_TOPIC_BASE, help="Base MQTT topic path")
    parser.add_argument("--once", action="store_true", help="Publish telemetry once and exit")

    args = parser.parse_args()

    probe = LinuxDesktopMonitorProbe(
        broker=args.broker,
        port=args.port,
        interval=args.interval,
        topic_base=args.topic_base
    )
    probe.run(run_once=args.once)

if __name__ == "__main__":
    main()
