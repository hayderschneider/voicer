// The voicer service on the session bus (dev.voicer.Daemon). Calls that record, paste or change
// behaviour are only accepted from GNOME Shell itself; the service checks the caller's PID.
// Shared by the extension and the preferences window (which uses the open calls: languages and
// the model store).
import Gio from 'gi://Gio';

export const BUS_NAME = 'dev.voicer.Daemon';
const OBJ_PATH = '/dev/voicer/Daemon';

const DaemonProxy = Gio.DBusProxy.makeProxyWrapper(`
<node>
  <interface name="dev.voicer.Daemon">
    <method name="Toggle"/>
    <method name="Hold"><arg type="b" direction="in"/></method>
    <method name="ToggleSend"/>
    <method name="Cancel"/>
    <method name="Repaste"/>
    <method name="RetryAvailable"><arg type="b" direction="out"/></method>
    <method name="Retry"/>
    <method name="DiscardRetry"/>
    <method name="Status"><arg type="s" direction="out"/><arg type="s" direction="out"/></method>
    <method name="Level"><arg type="d" direction="out"/></method>
    <method name="Info"><arg type="s" direction="out"/></method>
    <method name="Features"><arg type="a{sv}" direction="out"/></method>
    <method name="Settings"><arg type="a{sv}" direction="out"/></method>
    <method name="Configure"><arg type="a{sv}" direction="in"/></method>
    <method name="Languages"><arg type="a(ss)" direction="out"/></method>
    <method name="Models">
      <arg type="s" name="dir" direction="out"/>
      <arg type="s" name="source" direction="out"/>
      <arg type="aa{sv}" name="models" direction="out"/>
    </method>
    <method name="DownloadModel"><arg type="s" direction="in"/></method>
    <method name="CancelDownload"><arg type="s" direction="in"/></method>
    <method name="RemoveModel"><arg type="s" direction="in"/></method>
    <signal name="ModelsChanged"/>
    <signal name="DownloadProgress"><arg type="s"/><arg type="t"/><arg type="t"/></signal>
    <signal name="DownloadFinished"><arg type="s"/><arg type="s"/></signal>
    <method name="DictionaryPath"><arg type="s" direction="out"/></method>
    <method name="LastText"><arg type="s" direction="out"/></method>
    <method name="RecentDictations"><arg type="a(us)" direction="out"/></method>
    <method name="SpokenDictations"><arg type="a(us)" direction="out"/></method>
    <method name="CorrectDictation">
      <arg type="u" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/>
      <arg type="a(ss)" direction="out"/>
    </method>
    <method name="Correct"><arg type="s" direction="in"/><arg type="a(ss)" direction="out"/></method>
    <method name="Remember"><arg type="a(ss)" direction="in"/><arg type="u" direction="out"/></method>
    <method name="RememberChoices">
      <arg type="as" direction="in"/><arg type="a(ss)" direction="in"/>
      <arg type="u" direction="out"/>
    </method>
    <method name="Stats"><arg type="a(suu)" direction="out"/></method>
    <method name="ClearStats"/>
    <method name="Attach"/>
    <signal name="Preview"><arg type="s"/></signal>
    <signal name="Changed"><arg type="s"/><arg type="s"/></signal>
  </interface>
</node>`);

// Proxy without auto-start: the service is a systemd user unit, started at login.
export function connect(onReady) {
    return new DaemonProxy(Gio.DBus.session, BUS_NAME, OBJ_PATH, onReady, null,
        Gio.DBusProxyFlags.DO_NOT_AUTO_START | Gio.DBusProxyFlags.DO_NOT_LOAD_PROPERTIES);
}
