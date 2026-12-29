#!/usr/bin/env python3
import json
import sys

import gi

gi.require_version('Gio', '2.0')
from gi.repository import Gio, GLib

NAME = 'org.freedesktop.GeoClue2'
MANAGER = '/org/freedesktop/GeoClue2/Manager'
CLIENT = '/org/freedesktop/GeoClue2/Client/1'
LOCATION = '/org/freedesktop/GeoClue2/Location/1'
POSITION = {'Latitude': 48.8584, 'Longitude': 2.2945, 'Accuracy': 25.0, 'Altitude': 35.0, 'Speed': -1.0, 'Heading': -1.0}
XML = '''
<node>
  <interface name="org.freedesktop.GeoClue2.Manager">
    <method name="GetClient"><arg type="o" direction="out"/></method>
  </interface>
  <interface name="org.freedesktop.GeoClue2.Client">
    <method name="Start"/>
    <method name="Stop"/>
    <property name="Location" type="o" access="read"/>
    <property name="DesktopId" type="s" access="readwrite"/>
    <property name="RequestedAccuracyLevel" type="u" access="readwrite"/>
    <signal name="LocationUpdated"><arg type="o"/><arg type="o"/></signal>
  </interface>
  <interface name="org.freedesktop.GeoClue2.Location">
    <property name="Latitude" type="d" access="read"/>
    <property name="Longitude" type="d" access="read"/>
    <property name="Accuracy" type="d" access="read"/>
    <property name="Altitude" type="d" access="read"/>
    <property name="Speed" type="d" access="read"/>
    <property name="Heading" type="d" access="read"/>
  </interface>
</node>'''


def say(call, value=None):
    print(json.dumps({'call': call, 'value': value}), flush=True)


class GeoClue:
    def __init__(self, bus):
        self.bus = bus
        self.started = False
        self.client = {'DesktopId': GLib.Variant('s', ''), 'RequestedAccuracyLevel': GLib.Variant('u', 0)}
        for path, interface in zip((MANAGER, CLIENT, LOCATION), Gio.DBusNodeInfo.new_for_xml(XML).interfaces):
            bus.register_object(path, interface, self.call, self.get, self.set)

    def call(self, bus, sender, path, interface, method, arguments, invocation):
        say(method)
        if method == 'GetClient':
            return invocation.return_value(GLib.Variant('(o)', (CLIENT,)))
        self.started = method == 'Start'
        invocation.return_value(None)
        if self.started:
            changed = GLib.Variant('(oo)', ('/', LOCATION))
            self.bus.emit_signal(sender, CLIENT, f'{NAME}.Client', 'LocationUpdated', changed)

    def get(self, bus, sender, path, interface, name):
        if path == LOCATION:
            return GLib.Variant('d', POSITION[name])
        if name == 'Location':
            return GLib.Variant('o', LOCATION if self.started else '/')
        return self.client[name]

    def set(self, bus, sender, path, interface, name, value):
        say(name, value.unpack())
        self.client[name] = value
        return True


def main():
    loop = GLib.MainLoop()
    bus = Gio.bus_get_sync(Gio.BusType.SYSTEM)
    GeoClue(bus)
    Gio.bus_own_name_on_connection(bus, NAME, Gio.BusNameOwnerFlags.NONE,
                                   lambda *_: print('ready', flush=True), lambda *_: loop.quit())
    loop.run()
    return 1


if __name__ == '__main__':
    sys.exit(main())
