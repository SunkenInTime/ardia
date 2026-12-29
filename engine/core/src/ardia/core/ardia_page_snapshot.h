// Copyright 2026 Ardia. Apache-2.0.

#ifndef ARDIA_CORE_ARDIA_PAGE_SNAPSHOT_H_
#define ARDIA_CORE_ARDIA_PAGE_SNAPSHOT_H_

#include <cmath>
#include <cstdint>
#include <set>
#include <sstream>
#include <string>
#include <utility>

#include "base/time/time.h"
#include "third_party/blink/public/mojom/widget/platform_widget.mojom-blink.h"
#include "third_party/blink/renderer/bindings/core/v8/js_event_listener.h"
#include "third_party/blink/renderer/core/accessibility/ax_object_cache.h"
#include "third_party/blink/renderer/core/accessibility/ax_utilities_generated.h"
#include "third_party/blink/renderer/core/dom/document.h"
#include "third_party/blink/renderer/core/dom/dom_node_ids.h"
#include "third_party/blink/renderer/core/dom/element.h"
#include "third_party/blink/renderer/core/dom/events/event_target.h"
#include "third_party/blink/renderer/core/dom/node.h"
#include "third_party/blink/renderer/core/dom/shadow_root.h"
#include "third_party/blink/renderer/core/editing/editing_utilities.h"
#include "third_party/blink/renderer/core/event_type_names.h"
#include "third_party/blink/renderer/core/frame/local_dom_window.h"
#include "third_party/blink/renderer/core/frame/local_frame.h"
#include "third_party/blink/renderer/core/frame/local_frame_view.h"
#include "third_party/blink/renderer/core/frame/visual_viewport.h"
#include "third_party/blink/renderer/core/html/html_frame_owner_element.h"
#include "third_party/blink/renderer/core/html/html_slot_element.h"
#include "third_party/blink/renderer/core/html_names.h"
#include "third_party/blink/renderer/core/inspector/identifiers_factory.h"
#include "third_party/blink/renderer/core/inspector/inspector_dom_agent.h"
#include "third_party/blink/renderer/core/inspector/inspector_dom_snapshot_agent.h"
#include "third_party/blink/renderer/core/layout/hit_test_location.h"
#include "third_party/blink/renderer/core/layout/hit_test_request.h"
#include "third_party/blink/renderer/core/layout/hit_test_result.h"
#include "third_party/blink/renderer/core/layout/layout_view.h"
#include "third_party/blink/renderer/core/page/page.h"
#include "third_party/blink/renderer/core/paint/paint_layer_scrollable_area.h"
#include "third_party/blink/renderer/platform/bindings/dom_wrapper_world.h"
#include "third_party/blink/renderer/platform/wtf/hash_map.h"
#include "third_party/blink/renderer/platform/wtf/hash_set.h"
#include "third_party/blink/renderer/platform/wtf/text/ascii_ctype.h"
#include "third_party/blink/renderer/platform/wtf/text/wtf_string.h"
#include "ui/accessibility/ax_enums.mojom-blink.h"
#include "ui/accessibility/ax_mode.h"
#include "ui/accessibility/ax_node_data.h"
#include "ui/accessibility/ax_tree_update.h"

namespace blink {

inline bool ArdiaSensitiveAutocomplete(const String& value) {
  if (value.empty()) return false;
  String lowered = value.ToAsciiLower();
  wtf_size_t pos = 0;
  while (pos < lowered.length()) {
    while (pos < lowered.length() && IsAsciiSpace(lowered[pos])) ++pos;
    wtf_size_t start = pos;
    while (pos < lowered.length() && !IsAsciiSpace(lowered[pos])) ++pos;
    if (pos > start) {
      String token = lowered.substr(start, pos - start);
      if (token.starts_with("cc-") || token == "one-time-code" ||
          token == "current-password" || token == "new-password") {
        return true;
      }
    }
  }
  return false;
}

inline bool ArdiaHasNonExcludedListener(EventTarget& target,
                                        const AtomicString& type,
                                        v8::Isolate* isolate,
                                        int32_t excluded_script_id,
                                        bool* saw_any_listener) {
  EventListenerVector* listeners = target.GetEventListeners(type);
  if (!listeners || listeners->empty()) return false;
  if (saw_any_listener) *saw_any_listener = true;
  for (const auto& registration : *listeners) {
    auto* js = DynamicTo<JSEventListener>(registration->Callback());
    if (!js) return true;
    const DOMWrapperWorld& world = js->GetWorldForInspector();
    if (world.IsIsolatedWorld() &&
        world.NonMainWorldHumanReadableName() == "Ardia") {
      continue;
    }
    if (!world.IsMainWorld() || excluded_script_id < 0 || !isolate) return true;
    v8::HandleScope handle_scope(isolate);
    v8::Local<v8::Value> callback = js->GetListenerObject(target);
    if (callback.IsEmpty() || !callback->IsFunction()) return true;
    if (callback.As<v8::Function>()->ScriptId() != excluded_script_id) {
      return true;
    }
  }
  return false;
}

inline bool ArdiaNodeIsClickable(Node& node,
                                 v8::Isolate* isolate,
                                 int32_t excluded_script_id) {
  if (!node.WillRespondToMouseClickEvents()) return false;
  const AtomicString* click_types[] = {
      &event_type_names::kClick,       &event_type_names::kAuxclick,
      &event_type_names::kDblclick,    &event_type_names::kMousedown,
      &event_type_names::kMouseup,     &event_type_names::kPointerdown,
      &event_type_names::kPointerup,   &event_type_names::kTouchstart,
      &event_type_names::kTouchend,
  };
  bool saw_any = false;
  for (const AtomicString* type : click_types) {
    if (ArdiaHasNonExcludedListener(node, *type, isolate, excluded_script_id,
                                    &saw_any)) {
      return true;
    }
  }
  if (!saw_any) return true;
  auto* element = DynamicTo<Element>(node);
  return element &&
         (element->IsLink() || element->IsFormControlElement() ||
          element->IsFocusable() || IsEditable(*element));
}

inline String ArdiaNonNull(const String& value) {
  return value.IsNull() ? g_empty_string : value;
}

inline String ArdiaRoleName(ax::mojom::Role raw_role) {
  const auto role = static_cast<ax::mojom::blink::Role>(raw_role);
  const AtomicString& aria = InternalRoleToAriaRole(role);
  if (!aria.empty()) return ArdiaNonNull(aria.GetString());
  std::ostringstream stream;
  stream << role;
  std::string text = stream.str();
  return text.size() > 1 ? ArdiaNonNull(String::FromUtf8(text.substr(1)))
                         : g_empty_string;
}

inline Node* ArdiaShadowPiercingParent(Node* node) {
  if (!node) return nullptr;
  if (HTMLSlotElement* slot = node->AssignedSlot()) return slot;
  if (Node* parent = node->parentNode()) return parent;
  if (auto* shadow = DynamicTo<ShadowRoot>(node)) return &shadow->host();
  return nullptr;
}

inline void ArdiaCapturePageSnapshot(
    LocalFrame* root_frame,
    int32_t excluded_script_id,
    uint32_t max_frames,
    uint32_t max_dom_nodes,
    uint32_t max_ax_nodes,
    const Vector<String>& allowed_frame_tokens,
    mojom::blink::Widget::CaptureArdiaPageSnapshotCallback callback) {
  if (!root_frame || !root_frame->GetDocument()) {
    std::move(callback).Run(nullptr);
    return;
  }
  root_frame->GetDocument()->UpdateStyleAndLayout(
      DocumentUpdateReason::kInspector);

  auto snapshot = mojom::blink::ArdiaPageSnapshot::New();
  if (root_frame->IsOutermostMainFrame() && root_frame->GetPage()) {
    const float zoom = root_frame->LayoutZoomFactor();
    if (zoom > 0.0f) {
      const gfx::RectF visible =
          root_frame->GetPage()->GetVisualViewport().VisibleRect();
      snapshot->viewport =
          gfx::SizeF(visible.width() / zoom, visible.height() / zoom);
      snapshot->viewport_ok = true;
    }
  }

  HashSet<String> allowed;
  for (const String& token : allowed_frame_tokens) {
    if (!token.empty()) allowed.insert(token);
  }
  const bool filter_frames = !allowed.empty();
  const uint32_t frame_limit = max_frames > 0 ? max_frames : 24;
  const uint32_t dom_limit = max_dom_nodes > 0 ? max_dom_nodes : 500000;
  const uint32_t ax_limit = max_ax_nodes > 0 ? max_ax_nodes : 300000;

  HeapVector<Member<LocalFrame>> frames;
  HeapVector<Member<LocalFrame>> pending;
  pending.push_back(root_frame);
  while (!pending.empty()) {
    LocalFrame* current = pending.back();
    pending.pop_back();
    const String current_token = IdentifiersFactory::FrameId(current);
    if (filter_frames && !allowed.Contains(current_token)) continue;
    if (frames.size() >= frame_limit) {
      snapshot->frames_truncated = true;
      break;
    }
    frames.push_back(current);
    HeapVector<Member<LocalFrame>> children;
    for (Frame* child = current->Tree().FirstChild(); child;
         child = child->Tree().NextSibling()) {
      auto* local_child = DynamicTo<LocalFrame>(child);
      if (local_child && &local_child->LocalFrameRoot() == root_frame) {
        children.push_back(local_child);
      }
    }
    for (auto it = children.rbegin(); it != children.rend(); ++it) {
      pending.push_back(*it);
    }
  }

  uint32_t total_dom_nodes = 0;
  uint32_t total_ax_nodes = 0;
  for (LocalFrame* frame : frames) {
    Document* doc = frame->GetDocument();
    if (!doc) continue;
    doc->UpdateStyleAndLayout(DocumentUpdateReason::kInspector);
    v8::Isolate* isolate =
        frame->DomWindow() ? frame->DomWindow()->GetIsolate() : nullptr;
    const int32_t frame_excluded_script_id =
        (frame == root_frame && root_frame->IsOutermostMainFrame())
            ? excluded_script_id
            : -1;

    auto frame_snap = mojom::blink::ArdiaFrameSnapshot::New();
    frame_snap->frame_token = ArdiaNonNull(IdentifiersFactory::FrameId(frame));
    frame_snap->parent_frame_token = g_empty_string;
    if (Frame* parent = frame->Tree().Parent()) {
      frame_snap->parent_frame_token =
          ArdiaNonNull(IdentifiersFactory::FrameId(parent));
    }
    if (auto* owner = DynamicTo<HTMLFrameOwnerElement>(frame->Owner())) {
      frame_snap->owner_dom_node_id = IdentifiersFactory::IntIdForNode(owner);
    }
    frame_snap->document_url =
        ArdiaNonNull(InspectorDOMAgent::DocumentURLString(doc));
    if (doc->View() && doc->View()->LayoutViewport()) {
      const ScrollOffset off = doc->View()->LayoutViewport()->GetScrollOffset();
      frame_snap->scroll_offset = gfx::Vector2dF(off.x(), off.y());
    }

    bool has_bounds = false;
    HeapVector<Member<Node>> dom_stack;
    dom_stack.push_back(doc);
    while (!dom_stack.empty()) {
      Node* node = dom_stack.back();
      dom_stack.pop_back();
      if (!node || node->IsInUserAgentShadowRoot()) continue;
      if (total_dom_nodes >= dom_limit) {
        frame_snap->dom_truncated = true;
        break;
      }
      ++total_dom_nodes;
      auto dom_node = mojom::blink::ArdiaSnapshotDomNode::New();
      dom_node->backend_node_id = IdentifiersFactory::IntIdForNode(node);
      dom_node->child_frame_token = g_empty_string;
      if (LayoutObject* layout_object = node->GetLayoutObject()) {
        const PhysicalRect rect =
            InspectorDOMSnapshotAgent::RectInDocument(layout_object);
        dom_node->has_bounds = true;
        dom_node->bounds =
            gfx::RectF(rect.X().ToFloat(), rect.Y().ToFloat(),
                       rect.Width().ToFloat(), rect.Height().ToFloat());
        has_bounds = true;
        if (node == doc && frame_snap->frame_size.IsEmpty()) {
          frame_snap->frame_size = dom_node->bounds.size();
        }
        if (auto* element = DynamicTo<Element>(node)) {
          dom_node->has_client_rect = true;
          dom_node->client_rect = gfx::RectF(
              element->clientLeft(), element->clientTop(),
              element->clientWidth(), element->clientHeight());
        }
      }
      dom_node->clickable =
          ArdiaNodeIsClickable(*node, isolate, frame_excluded_script_id);
      if (auto* element = DynamicTo<Element>(node)) {
        const AtomicString& type_attr =
            element->getAttribute(html_names::kTypeAttr);
        const AtomicString& auto_attr =
            element->getAttribute(html_names::kAutocompleteAttr);
        dom_node->sensitive =
            EqualIgnoringAsciiCase(type_attr, "password") ||
            ArdiaSensitiveAutocomplete(auto_attr.GetString());
        if (auto* frame_owner = DynamicTo<HTMLFrameOwnerElement>(element)) {
          if (Frame* child_frame = frame_owner->ContentFrame()) {
            dom_node->child_frame_token =
                ArdiaNonNull(IdentifiersFactory::FrameId(child_frame));
          }
        }
      }
      frame_snap->dom_nodes.push_back(std::move(dom_node));

      HeapVector<Member<Node>> next;
      if (auto* element = DynamicTo<Element>(node)) {
        if (ShadowRoot* shadow = element->GetShadowRoot()) {
          if (!shadow->IsUserAgent()) next.push_back(shadow);
        }
      }
      for (Node* child = node->firstChild(); child;
           child = child->nextSibling()) {
        next.push_back(child);
      }
      for (auto it = next.rbegin(); it != next.rend(); ++it) {
        dom_stack.push_back(*it);
      }
    }

    frame_snap->classified = !frame_snap->document_url.empty() &&
                             !frame_snap->dom_nodes.empty() && has_bounds;

    const uint32_t ax_budget =
        ax_limit > total_ax_nodes ? ax_limit - total_ax_nodes : 0;
    if (ax_budget > 0) {
      ui::AXTreeUpdate tree_update;
      std::set<ui::AXSerializationErrorFlag> errors;
      AXObjectCache* cache = AXObjectCache::CreateSnapshotter(
          *doc, ui::AXMode(ui::AXMode::kWebContents | ui::AXMode::kHTML));
      if (cache) {
        cache->SerializeEntireTreeAndDispose(
            ax_budget, base::Milliseconds(2500), &tree_update, &errors);
      }
      if (!errors.empty()) frame_snap->ax_truncated = true;
      HashMap<int32_t, int32_t> parent_by_id;
      for (const ui::AXNodeData& ax : tree_update.nodes) {
        for (int32_t child_id : ax.child_ids) {
          if (child_id != 0) parent_by_id.Set(child_id, ax.id);
        }
      }
      const int32_t focus_id = tree_update.tree_data.focus_id;
      const String tree_url =
          ArdiaNonNull(String::FromUtf8(tree_update.tree_data.url));
      for (const ui::AXNodeData& ax : tree_update.nodes) {
        auto out_ax = mojom::blink::ArdiaSnapshotAxNode::New();
        out_ax->node_id = ax.id;
        auto parent_it = parent_by_id.find(ax.id);
        out_ax->parent_id =
            (ax.id == tree_update.root_id || parent_it == parent_by_id.end())
                ? 0
                : parent_it->value;
        out_ax->backend_dom_node_id =
            (ax.id > 0 && DOMNodeIds::NodeForId(static_cast<DOMNodeId>(ax.id)))
                ? ax.id
                : 0;
        out_ax->ignored = ax.IsIgnored();
        out_ax->role = ArdiaRoleName(ax.role);
        out_ax->name = ArdiaNonNull(String::FromUtf8(
            ax.GetStringAttribute(ax::mojom::StringAttribute::kName)));
        std::string value_str =
            ax.GetStringAttribute(ax::mojom::StringAttribute::kValue);
        if (value_str.empty() &&
            ax.HasFloatAttribute(ax::mojom::FloatAttribute::kValueForRange)) {
          std::ostringstream vs;
          vs << ax.GetFloatAttribute(ax::mojom::FloatAttribute::kValueForRange);
          value_str = vs.str();
        }
        out_ax->value = ArdiaNonNull(String::FromUtf8(value_str));
        out_ax->url = g_empty_string;
        std::string url_str =
            ax.GetStringAttribute(ax::mojom::StringAttribute::kUrl);
        if (!url_str.empty()) {
          out_ax->url = ArdiaNonNull(String::FromUtf8(url_str));
        } else if (ax.id == tree_update.root_id) {
          out_ax->url =
              !tree_url.empty() ? tree_url : frame_snap->document_url;
        }
        out_ax->editable = ax.HasState(ax::mojom::State::kEditable);
        out_ax->disabled =
            ax.GetRestriction() == ax::mojom::Restriction::kDisabled;
        out_ax->focused = focus_id != 0 && ax.id == focus_id;
        out_ax->modal = ax.GetBoolAttribute(ax::mojom::BoolAttribute::kModal);
        switch (ax.GetCheckedState()) {
          case ax::mojom::CheckedState::kTrue: out_ax->checked = 1; break;
          case ax::mojom::CheckedState::kFalse: out_ax->checked = 0; break;
          case ax::mojom::CheckedState::kMixed: out_ax->checked = 2; break;
          default: out_ax->checked = -1; break;
        }
        out_ax->expanded = ax.HasState(ax::mojom::State::kExpanded)    ? 1
                           : ax.HasState(ax::mojom::State::kCollapsed) ? 0
                                                                       : -1;
        out_ax->child_ids.ReserveInitialCapacity(
            static_cast<wtf_size_t>(ax.child_ids.size()));
        for (int32_t child_id : ax.child_ids) {
          out_ax->child_ids.push_back(child_id);
        }
        frame_snap->ax_nodes.push_back(std::move(out_ax));
      }
      total_ax_nodes += static_cast<uint32_t>(tree_update.nodes.size());
    } else {
      frame_snap->ax_truncated = true;
    }

    snapshot->frames.push_back(std::move(frame_snap));
  }

  std::move(callback).Run(std::move(snapshot));
}

inline void ArdiaRunHitProbe(
    LocalFrame* root_frame,
    double x,
    double y,
    int32_t target_backend_node_id,
    bool has_target,
    int32_t excluded_script_id,
    mojom::blink::Widget::RunArdiaHitProbeCallback callback) {
  auto out = mojom::blink::ArdiaHitProbeResult::New();
  out->error = g_empty_string;
  out->hit_frame_id = g_empty_string;
  out->hit_node_name = g_empty_string;
  out->owned_frame_id = g_empty_string;
  if (!root_frame || !root_frame->GetDocument() || !root_frame->View() ||
      !root_frame->View()->GetScrollableArea()) {
    std::move(callback).Run(nullptr);
    return;
  }
  Document* document = root_frame->GetDocument();
  document->UpdateStyleAndLayout(DocumentUpdateReason::kInspector);
  LocalFrameView* frame_view = root_frame->View();
  if (!frame_view || !frame_view->GetScrollableArea() ||
      !root_frame->ContentLayoutObject()) {
    std::move(callback).Run(nullptr);
    return;
  }
  const float css_to_physical = root_frame->LayoutZoomFactor();
  if (!(css_to_physical > 0.0f)) {
    std::move(callback).Run(nullptr);
    return;
  }
  const float physical_to_css = 1.0f / css_to_physical;
  const ScrollOffset page_offset =
      frame_view->GetScrollableArea()->GetScrollOffset();
  const double doc_x = std::round(page_offset.x() * physical_to_css + x);
  const double doc_y = std::round(page_offset.y() * physical_to_css + y);
  if (!std::isfinite(doc_x) || !std::isfinite(doc_y) ||
      std::abs(doc_x) > 10000000.0 || std::abs(doc_y) > 10000000.0) {
    out->ok = false;
    out->error = "ardia: that point is outside the page";
    std::move(callback).Run(std::move(out));
    return;
  }

  const PhysicalOffset document_point(
      LayoutUnit(doc_x * css_to_physical),
      LayoutUnit(doc_y * css_to_physical));
  const HitTestRequest request(HitTestRequest::kMove |
                               HitTestRequest::kReadOnly |
                               HitTestRequest::kAllowChildFrameContent);
  const HitTestLocation location(frame_view->DocumentToFrame(document_point));
  HitTestResult hit_result(request, location);
  root_frame->ContentLayoutObject()->HitTest(location, hit_result);
  hit_result.SetToShadowHostIfInUAShadowRoot();
  Node* node = hit_result.InnerPossiblyPseudoNode();
  while (node && node->getNodeType() == Node::kTextNode) {
    node = node->parentNode();
  }
  if (!node) {
    out->ok = false;
    out->error = "ardia: nothing is drawn at that point";
    std::move(callback).Run(std::move(out));
    return;
  }

  out->ok = true;
  out->hit_backend_node_id = IdentifiersFactory::IntIdForNode(node);
  out->hit_frame_id =
      ArdiaNonNull(IdentifiersFactory::FrameId(node->GetDocument().GetFrame()));
  out->hit_node_name = ArdiaNonNull(node->nodeName());
  if (auto* owner = DynamicTo<HTMLFrameOwnerElement>(node)) {
    if (Frame* owned_frame = owner->ContentFrame()) {
      out->owned_frame_id =
          ArdiaNonNull(IdentifiersFactory::FrameId(owned_frame));
      if (owned_frame->IsRemoteFrame()) {
        if (has_target && target_backend_node_id == out->hit_backend_node_id) {
          out->has_target_result = true;
          out->occluded = false;
          out->target_found = true;
        }
        std::move(callback).Run(std::move(out));
        return;
      }
    }
  }

  if (has_target) {
    if (target_backend_node_id == out->hit_backend_node_id) {
      out->has_target_result = true;
      out->occluded = false;
      out->target_found = true;
    } else {
      Node* target_node =
          target_backend_node_id > 0
              ? DOMNodeIds::NodeForId(
                    static_cast<DOMNodeId>(target_backend_node_id))
              : nullptr;
      if (!target_node || !target_node->isConnected() ||
          !root_frame->GetPage() ||
          target_node->GetDocument().GetPage() != root_frame->GetPage()) {
        out->ok = false;
        out->error = "ardia: there's no node with that backendNodeId";
        std::move(callback).Run(std::move(out));
        return;
      }
      if (&target_node->GetDocument() != &node->GetDocument()) {
        out->has_target_result = true;
        out->occluded = true;
        out->target_found = false;
      } else {
        bool inside = false;
        Node* cur = node;
        for (int i = 0; cur && i < 4096; ++i) {
          if (cur == target_node) {
            inside = true;
            break;
          }
          cur = ArdiaShadowPiercingParent(cur);
        }
        out->has_target_result = true;
        out->occluded = !inside;
        out->target_found = true;
      }
    }
  }

  const AtomicString* click_types[] = {
      &event_type_names::kClick,       &event_type_names::kAuxclick,
      &event_type_names::kDblclick,    &event_type_names::kMousedown,
      &event_type_names::kMouseup,     &event_type_names::kPointerdown,
      &event_type_names::kPointerup,   &event_type_names::kTouchstart,
      &event_type_names::kTouchend,
  };
  LocalFrame* hit_frame = node->GetDocument().GetFrame();
  v8::Isolate* isolate =
      hit_frame && hit_frame->DomWindow() ? hit_frame->DomWindow()->GetIsolate()
                                          : nullptr;
  const int32_t doc_excluded_script_id =
      (&node->GetDocument() == document && root_frame->IsOutermostMainFrame())
          ? excluded_script_id
          : -1;
  Node* cur = node;
  for (int i = 0; cur && out->ancestors.size() < 32 && i < 4096; ++i) {
    if (auto* element = DynamicTo<Element>(cur)) {
      auto ancestor = mojom::blink::ArdiaHitAncestor::New();
      ancestor->backend_node_id = IdentifiersFactory::IntIdForNode(element);
      ancestor->node_name = ArdiaNonNull(element->nodeName());
      for (const AtomicString* type : click_types) {
        if (ArdiaHasNonExcludedListener(*element, *type, isolate,
                                        doc_excluded_script_id, nullptr)) {
          ancestor->click_types.push_back(ArdiaNonNull(type->GetString()));
        }
      }
      out->ancestors.push_back(std::move(ancestor));
    }
    cur = ArdiaShadowPiercingParent(cur);
  }
  std::move(callback).Run(std::move(out));
}

}

#endif
