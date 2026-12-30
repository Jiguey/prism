#!/usr/bin/env python3
"""M0 experiment: does a StatusNotifierItem registered from a plain process
receive left-click Activate(x, y) on this Plasma session?

Run:  python3 tools/m0/sni_activate.py
Then find the icon in the tray (check "Show hidden icons" if needed), then
left-click, middle-click, right-click it. Ctrl+C to quit. Nothing is written
to disk; the item disappears when the script exits.
"""
import os, sys
import gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib

SNI_XML = """
<node><interface name="org.kde.StatusNotifierItem">
  <property name="Category" type="s" access="read"/>
  <property name="Id" type="s" access="read"/>
  <property name="Title" type="s" access="read"/>
  <property name="Status" type="s" access="read"/>
  <property name="IconName" type="s" access="read"/>
  <property name="ItemIsMenu" type="b" access="read"/>
  <property name="Menu" type="o" access="read"/>
  <method name="Activate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
  <method name="SecondaryActivate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
  <method name="ContextMenu"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
  <method name="Scroll"><arg type="i" direction="in"/><arg type="s" direction="in"/></method>
  <signal name="NewStatus"><arg type="s"/></signal>
</interface></node>"""

PROPS = {
    "Category": GLib.Variant("s", "ApplicationStatus"),
    "Id": GLib.Variant("s", "prism-m0-test"),
    "Title": GLib.Variant("s", "Prism M0 test"),
    "Status": GLib.Variant("s", "Active"),
    "IconName": GLib.Variant("s", "applications-graphics"),
    "ItemIsMenu": GLib.Variant("b", False),   # False => primary click calls Activate
    "Menu": GLib.Variant("o", "/NO_DBUSMENU"),
}

def on_call(conn, sender, path, iface, method, params, inv):
    print(f"[{GLib.get_real_time()//1000 % 100000:>5} ms] {method}{params.unpack()}", flush=True)
    inv.return_value(None)

def get_prop(conn, sender, path, iface, name):
    return PROPS[name]

def main():
    conn = Gio.bus_get_sync(Gio.BusType.SESSION, None)
    node = Gio.DBusNodeInfo.new_for_xml(SNI_XML)
    conn.register_object("/StatusNotifierItem", node.interfaces[0], on_call, get_prop, None)
    name = f"org.kde.StatusNotifierItem-{os.getpid()}-1"
    Gio.bus_own_name_on_connection(conn, name, Gio.BusNameOwnerFlags.NONE, None, None)
    conn.call_sync("org.kde.StatusNotifierWatcher", "/StatusNotifierWatcher",
                   "org.kde.StatusNotifierWatcher", "RegisterStatusNotifierItem",
                   GLib.Variant("(s)", (name,)), None, Gio.DBusCallFlags.NONE, 2000, None)
    print(f"Registered {name}. Click the tray icon (left / middle / right). Ctrl+C to quit.", flush=True)
    try:
        GLib.MainLoop().run()
    except KeyboardInterrupt:
        pass

if __name__ == "__main__":
    sys.exit(main())
