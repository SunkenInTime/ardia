#import "ardia/core/public/ArdiaCore.h"

#include <string>

#include "base/strings/sys_string_conversions.h"
#include "chrome/browser/ardia/ac_engine.h"
#include "chrome/browser/extensions/api/side_panel/side_panel_service.h"
#include "chrome/browser/extensions/extension_action_runner.h"
#include "content/public/browser/web_contents.h"
#include "extensions/browser/extension_action.h"
#include "extensions/browser/extension_action_manager.h"
#include "extensions/browser/extension_registry.h"
#include "extensions/common/extension.h"
#include "third_party/skia/include/core/SkColor.h"
#import "ardia/core/ardiacore_api_internal.h"
#import "ardia/core/ardiacore_internal.h"
#import "ardia/core/ardiacore_tab_internal.h"

using ardiacore::NS;

namespace {

id HexColor(SkColor color) {
  if (!SkColorGetA(color)) {
    return NSNull.null;
  }
  return [NSString stringWithFormat:@"#%02x%02x%02x", SkColorGetR(color),
                                    SkColorGetG(color), SkColorGetB(color)];
}

}

@implementation ArdiaCoreTab (Extensions)

- (NSString*)executeExtensionAction:(NSString*)extensionId {
  if (!_contents) {
    return @"none";
  }
  const extensions::Extension* extension =
      extensions::ExtensionRegistry::Get(_contents->GetBrowserContext())
          ->enabled_extensions()
          .GetByID(base::SysNSStringToUTF8(extensionId));
  auto* runner = extensions::ExtensionActionRunner::GetForWebContents(_contents);
  if (!extension || !runner) {
    return @"none";
  }
  switch (runner->RunAction(extension, true)) {
    case extensions::ExtensionAction::ShowAction::kShowPopup:
      return @"popup";
    case extensions::ExtensionAction::ShowAction::kToggleSidePanel:
      return @"sidePanel";
    case extensions::ExtensionAction::ShowAction::kNone:
      return @"none";
  }
  return @"none";
}

- (NSDictionary<NSString*, NSDictionary*>*)actionStatesForExtensions:
    (NSArray<NSString*>*)extensionIds {
  NSMutableDictionary* states = [NSMutableDictionary dictionary];
  if (!_contents) {
    return states;
  }
  content::BrowserContext* context = _contents->GetBrowserContext();
  const int tab_id = self.tabId;
  for (NSString* extensionId in extensionIds) {
    const extensions::Extension* extension =
        extensions::ExtensionRegistry::Get(context)->enabled_extensions().GetByID(
            base::SysNSStringToUTF8(extensionId));
    extensions::ExtensionAction* action =
        extension ? extensions::ExtensionActionManager::Get(context)
                        ->GetExtensionAction(*extension)
                  : nullptr;
    if (!action) {
      continue;
    }
    NSString* badge = NS(action->GetDisplayBadgeText(tab_id));
    states[extensionId] = @{
      @"title" : NS(action->GetTitle(tab_id)),
      @"badgeText" : [badge hasPrefix:@"<<"] ? @"" : badge,
      @"badgeColor" : HexColor(action->GetBadgeBackgroundColor(tab_id)),
      @"badgeTextColor" : HexColor(action->GetBadgeTextColor(tab_id)),
      @"popup" : NS(action->GetPopupUrl(tab_id).spec()),
      @"enabled" : @(action->GetIsVisible(tab_id)),
      @"icon" : NS(ardia::ExtensionActionIcon(context, action, tab_id)),
    };
  }
  return states;
}

- (NSString*)sidePanelURLForExtension:(NSString*)extensionId {
  if (!_contents) {
    return nil;
  }
  content::BrowserContext* context = _contents->GetBrowserContext();
  const extensions::Extension* extension =
      extensions::ExtensionRegistry::Get(context)->enabled_extensions().GetByID(
          base::SysNSStringToUTF8(extensionId));
  auto* service = extension ? extensions::SidePanelService::Get(context) : nullptr;
  if (!service) {
    return nil;
  }
  auto options = service->GetOptions(*extension, self.tabId);
  if (!options.path || !options.enabled.value_or(false)) {
    return nil;
  }
  return NS(extension->GetResourceURL(*options.path).spec());
}

@end
