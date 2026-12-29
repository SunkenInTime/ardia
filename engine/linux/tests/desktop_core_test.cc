#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>

#include <cassert>
#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <optional>
#include <sstream>
#include <string>
#include <vector>

#include "ardia/linux/ac_linux_desktop_core.cc"

namespace desktop = ardia::linux_desktop;

namespace {

void Write(const std::string& path, const std::string& text, mode_t mode = 0644) {
  std::filesystem::create_directories(std::filesystem::path(path).parent_path());
  std::ofstream out(path, std::ios::binary | std::ios::trunc);
  out << text;
  out.close();
  assert(chmod(path.c_str(), mode) == 0);
}

std::string Slurp(const std::string& path) {
  std::ifstream in(path, std::ios::binary);
  std::stringstream all;
  all << in.rdbuf();
  return all.str();
}

mode_t Mode(const std::string& path) {
  struct stat info;
  assert(lstat(path.c_str(), &info) == 0);
  return info.st_mode & 07777;
}

bool Exists(const std::string& path) {
  struct stat info;
  return lstat(path.c_str(), &info) == 0;
}

std::vector<std::string> Listing(const std::string& folder) {
  std::vector<std::string> names;
  for (const auto& entry : std::filesystem::directory_iterator(folder)) names.push_back(entry.path().filename());
  return names;
}

desktop::Install Installed(const std::string& root) {
  desktop::Install install;
  install.autostart_directory = root + "/home/config/autostart";
  install.search_path = {root + "/empty", root + "/usr/bin"};
  install.launcher = root + "/usr/bin/ardia";
  install.executable = root + "/usr/lib/ardia/ardia";
  Write(install.launcher, "#!/bin/sh\n", 0755);
  Write(install.executable, "#!/bin/sh\n", 0755);
  return install;
}

void Entries() {
  const auto keys = desktop::ParseEntry(
      "# a comment\n\n[Desktop Entry]\r\nType=Application\nName = Ardia \nName[fr]=Ardia FR\nExec=/opt/a\\sb/ardia %U\n"
      "Hidden=false\n[Desktop Action new]\nExec=/other\nName=New\n");
  assert(keys && keys->size() == 4);
  assert(keys->at("Type") == "Application" && keys->at("Name") == "Ardia" && keys->at("Hidden") == "false");
  assert(keys->at("Exec") == "/opt/a b/ardia %U");
  assert(!desktop::ParseEntry(""));
  assert(!desktop::ParseEntry("Type=Application\n[Desktop Entry]\n"));
  assert(!desktop::ParseEntry("[Other]\nType=Application\n"));
  assert(!desktop::ParseEntry("[Desktop Entry]\nno equals sign\n"));
  assert(!desktop::ParseEntry("[Desktop Entry]\nBad Key=1\n"));
  assert(!desktop::ParseEntry("[Desktop Entry\nType=Application\n"));
  assert(!desktop::ParseEntry("[Desktop Entry]\nType=Application\n[Desktop Entry]\nType=Link\n"));
  assert(!desktop::ParseEntry(std::string("[Desktop Entry]\nType=A\0pplication\n", 33)));
  assert(!desktop::ParseEntry("[Desktop Entry]\n" + std::string(desktop::kEntryLimit, '#')));
  const auto first = desktop::ParseEntry("[Desktop Entry]\nExec=/first\nExec=/second\nTrailing=a\\");
  assert(first && first->at("Exec") == "/first" && first->at("Trailing") == "a\\");

  assert(desktop::ExecProgram("ardia %U") == std::string("ardia"));
  assert(desktop::ExecProgram("  /usr/bin/ardia") == std::string("/usr/bin/ardia"));
  assert(desktop::ExecProgram("\"/opt/my apps/ardia\" %U") == std::string("/opt/my apps/ardia"));
  assert(desktop::ExecProgram("\"/opt/a\\$b\\\\c\\\"d\\`e\" --flag") == std::string("/opt/a$b\\c\"d`e"));
  assert(desktop::ExecProgram("/opt/100%%/ardia") == std::string("/opt/100%/ardia"));
  assert(!desktop::ExecProgram(""));
  assert(!desktop::ExecProgram("   "));
  assert(!desktop::ExecProgram("\"/opt/unterminated"));
  assert(!desktop::ExecProgram("\"/opt/a\"b"));
  assert(!desktop::ExecProgram("\"/opt/a\\"));
  assert(!desktop::ExecProgram("%U"));
  assert(!desktop::ExecProgram("/opt/$HOME/ardia"));
  assert(!desktop::ExecProgram("\"\""));

  assert(desktop::QuoteExec("/usr/bin/ardia") == "/usr/bin/ardia");
  assert(desktop::QuoteExec("/opt/my apps/ardia") == "\"/opt/my apps/ardia\"");
  assert(desktop::QuoteExec("/opt/a$b/ardia") == "\"/opt/a\\\\$b/ardia\"");
  assert(desktop::QuoteExec("").empty());
  assert(desktop::QuoteExec("/opt/a\nb/ardia").empty());
  assert(desktop::QuoteExec("/opt/a\x7f/ardia").empty());
  for (const std::string path : {"/usr/bin/ardia", "/opt/my apps/ardia", "/opt/a$b/ardia", "/opt/a\\b/ardia",
                                 "/opt/a\"b/ardia", "/opt/a`b/ardia", "/opt/100%/ardia", "/opt/a=b/ardia",
                                 "/opt/a'b (c)/ardia", "/opt/ünï/ardia", "/opt/a%U b/ardia"}) {
    const auto keys_back = desktop::ParseEntry("[Desktop Entry]\nExec=" + desktop::QuoteExec(path) + "\n");
    assert(keys_back);
    assert(desktop::ExecProgram(keys_back->at("Exec")) == path);
  }
}

void Tools(const std::string& root) {
  const desktop::Install install = Installed(root);
  assert(desktop::FindTool(install, "ardia") == install.launcher);
  assert(desktop::FindTool(install, "xdg-settings").empty());
  assert(desktop::FindTool(install, "../bin/ardia").empty());
  assert(desktop::FindTool(install, "").empty());
  Write(root + "/usr/bin/plain", "data\n", 0644);
  assert(desktop::FindTool(install, "plain").empty());

  assert(symlink(install.launcher.c_str(), (root + "/link").c_str()) == 0);
  for (const std::string& ours : {install.launcher, install.executable, std::string("ardia"), root + "/link"}) {
    assert(desktop::LaunchesThisInstall(ours + " %U", install));
  }
  Write(root + "/other/bin/ardia", "#!/bin/sh\n", 0755);
  for (const std::string& other : {root + "/other/bin/ardia", root + "/gone/ardia", std::string("usr/bin/ardia")}) {
    assert(!desktop::LaunchesThisInstall(other + " %U", install));
  }
  desktop::Install pathless = install;
  pathless.search_path.clear();
  assert(!desktop::LaunchesThisInstall("ardia %U", pathless));
}

void Login(const std::string& root) {
  desktop::Install install = Installed(root);
  const std::string folder = install.autostart_directory;
  const std::string entry = folder + "/ardia.desktop";
  assert(desktop::LoginStatusName(desktop::LoginStatus::kEnabled) == "enabled");
  assert(desktop::LoginStatusName(desktop::LoginStatus::kNotRegistered) == "notRegistered");
  assert(desktop::LoginStatusName(desktop::LoginStatus::kNotFound) == "notFound");

  assert(desktop::LaunchAtLoginStatus(install) == desktop::LoginStatus::kNotRegistered);
  assert(desktop::SetLaunchAtLogin(install, false).ok);
  assert(!Exists(root + "/home/config"));

  assert(desktop::SetLaunchAtLogin(install, true).ok);
  assert(Slurp(entry) == "[Desktop Entry]\nType=Application\nName=Ardia\nExec=" + install.launcher +
                             "\nIcon=ardia\nTerminal=false\nX-GNOME-Autostart-enabled=true\n");
  assert(Slurp(entry) == desktop::AutostartEntry(install));
  assert(Mode(entry) == 0644);
  assert(Mode(folder) == 0700 && Mode(root + "/home/config") == 0700);
  assert(Listing(folder) == std::vector<std::string>{"ardia.desktop"});
  assert(desktop::LaunchAtLoginStatus(install) == desktop::LoginStatus::kEnabled);
  assert(desktop::SetLaunchAtLogin(install, true).ok);
  assert(Listing(folder) == std::vector<std::string>{"ardia.desktop"});

  Write(entry, desktop::AutostartEntry(install) + "Hidden=true\n");
  assert(desktop::LaunchAtLoginStatus(install) == desktop::LoginStatus::kNotRegistered);
  Write(entry, "[Desktop Entry]\nType=Application\nExec=" + install.launcher + "\nX-GNOME-Autostart-enabled=false\n");
  assert(desktop::LaunchAtLoginStatus(install) == desktop::LoginStatus::kNotRegistered);
  Write(entry, "[Desktop Entry]\nType=Application\nExec=" + install.launcher + " --flag\n");
  assert(desktop::LaunchAtLoginStatus(install) == desktop::LoginStatus::kEnabled);
  Write(entry, "[Desktop Entry]\nType=Application\nExec=" + root + "/other/ardia\n");
  assert(desktop::LaunchAtLoginStatus(install) == desktop::LoginStatus::kNotRegistered);
  Write(entry, "[Desktop Entry]\nType=Application\n");
  assert(desktop::LaunchAtLoginStatus(install) == desktop::LoginStatus::kNotRegistered);
  Write(entry, "garbage");
  assert(desktop::LaunchAtLoginStatus(install) == desktop::LoginStatus::kNotRegistered);
  assert(desktop::SetLaunchAtLogin(install, true).ok);
  assert(desktop::LaunchAtLoginStatus(install) == desktop::LoginStatus::kEnabled);

  assert(unlink(entry.c_str()) == 0);
  const std::string elsewhere = root + "/elsewhere.desktop";
  Write(elsewhere, "keep me\n");
  assert(symlink(elsewhere.c_str(), entry.c_str()) == 0);
  assert(desktop::SetLaunchAtLogin(install, true).ok);
  assert(Slurp(elsewhere) == "keep me\n");
  assert(Mode(entry) == 0644 && Slurp(entry) == desktop::AutostartEntry(install));
  assert(symlink(elsewhere.c_str(), (folder + "/.ardia.desktop." + std::to_string(getpid()) + ".3.tmp").c_str()) == 0);
  assert(desktop::SetLaunchAtLogin(install, true).ok);
  assert(Slurp(elsewhere) == "keep me\n");

  assert(desktop::SetLaunchAtLogin(install, false).ok);
  assert(!Exists(entry));
  assert(desktop::LaunchAtLoginStatus(install) == desktop::LoginStatus::kNotRegistered);
  assert(desktop::SetLaunchAtLogin(install, false).ok);

  assert(mkdir(entry.c_str(), 0755) == 0);
  Write(entry + "/inside", "x");
  auto change = desktop::SetLaunchAtLogin(install, true);
  assert(!change.ok && change.code == "ERR_LOGIN_ITEM" && !change.message.empty());
  assert(Listing(folder).size() == 2);
  assert(!desktop::SetLaunchAtLogin(install, false).ok);
  assert(desktop::LaunchAtLoginStatus(install) == desktop::LoginStatus::kNotRegistered);

  desktop::Install blocked = install;
  blocked.autostart_directory = root + "/blocked/autostart";
  Write(root + "/blocked", "a file\n");
  assert(!desktop::SetLaunchAtLogin(blocked, true).ok);
  assert(desktop::SetLaunchAtLogin(blocked, false).ok);
  assert(desktop::LaunchAtLoginStatus(blocked) == desktop::LoginStatus::kNotRegistered);

  desktop::Install linked = install;
  linked.autostart_directory = root + "/dotfiles-link/autostart";
  assert(mkdir((root + "/dotfiles").c_str(), 0755) == 0);
  assert(symlink((root + "/dotfiles").c_str(), (root + "/dotfiles-link").c_str()) == 0);
  assert(desktop::SetLaunchAtLogin(linked, true).ok);
  assert(Slurp(root + "/dotfiles/autostart/ardia.desktop") == desktop::AutostartEntry(install));
  assert(desktop::LaunchAtLoginStatus(linked) == desktop::LoginStatus::kEnabled);

  desktop::Install homeless = install;
  homeless.autostart_directory.clear();
  assert(desktop::LaunchAtLoginStatus(homeless) == desktop::LoginStatus::kNotFound);
  assert(!desktop::SetLaunchAtLogin(homeless, true).ok && !desktop::SetLaunchAtLogin(homeless, false).ok);
  homeless.autostart_directory = "relative/autostart";
  assert(desktop::LaunchAtLoginStatus(homeless) == desktop::LoginStatus::kNotFound);
  assert(!desktop::SetLaunchAtLogin(homeless, true).ok);

  desktop::Install raw = install;
  raw.autostart_directory = root + "/raw/autostart";
  raw.launcher = root + "/out/bin/ardia";
  assert(desktop::LaunchAtLoginStatus(raw) == desktop::LoginStatus::kNotFound);
  change = desktop::SetLaunchAtLogin(raw, true);
  assert(!change.ok && change.message == "This copy of Ardia has no launcher to start at login");
  assert(!Exists(root + "/raw"));
  Write(raw.launcher, "#!/bin/sh\n", 0644);
  assert(desktop::LaunchAtLoginStatus(raw) == desktop::LoginStatus::kNotFound);
  raw.launcher.clear();
  assert(desktop::LaunchAtLoginStatus(raw) == desktop::LoginStatus::kNotFound);
  assert(!desktop::SetLaunchAtLogin(raw, true).ok);

  desktop::Install spaced = install;
  spaced.autostart_directory = root + "/spaced/autostart";
  spaced.launcher = root + "/My Apps $1 100%/bin/ardia";
  spaced.executable.clear();
  Write(spaced.launcher, "#!/bin/sh\n", 0755);
  assert(desktop::SetLaunchAtLogin(spaced, true).ok);
  assert(desktop::LaunchAtLoginStatus(spaced) == desktop::LoginStatus::kEnabled);
  assert(desktop::LaunchAtLoginStatus(install) == desktop::LoginStatus::kNotRegistered);
  spaced.launcher = root + "/new\nline/ardia";
  Write(spaced.launcher, "#!/bin/sh\n", 0755);
  assert(desktop::LaunchAtLoginStatus(spaced) == desktop::LoginStatus::kNotFound);
  assert(!desktop::SetLaunchAtLogin(spaced, true).ok);
}

void Schemes() {
  for (const char* allowed : {"mailto", "MAILTO", "https", "http", "tel", "x-scheme+handler.v2", "zoommtg"}) {
    assert(desktop::ExternalSchemeAllowed(allowed));
  }
  for (const char* denied : {"", "file", "FILE", "javascript", "JavaScript", "data", "blob", "about", "view-source",
                             "chrome", "chrome-extension", "chrome-untrusted", "devtools", "filesystem", "vbscript",
                             "1mail", "mail to", "mail:to", "-mail", "ma\nil"}) {
    assert(!desktop::ExternalSchemeAllowed(denied));
  }
  assert(!desktop::ExternalSchemeAllowed(std::string(65, 'a')));
  assert(!desktop::ExternalSchemeAllowed(std::string("ma\0il", 5)));
}

}

int main(int argc, char** argv) {
  assert(argc == 3);
  const std::string scenario = argv[1];
  const std::string root = argv[2];
  if (scenario == "entries") Entries();
  else if (scenario == "tools") Tools(root);
  else if (scenario == "login") Login(root);
  else if (scenario == "schemes") Schemes();
  else return 2;
  std::puts("ok");
  return 0;
}
