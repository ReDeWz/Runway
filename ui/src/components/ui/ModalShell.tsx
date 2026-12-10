import { type JSX, Show } from "solid-js";
import { IconClose } from "../Icons";

export interface ModalShellProps {
  title: string;
  width?: string;
  headerActions?: JSX.Element;
  footer?: JSX.Element;
  onClose: () => void;
  children: JSX.Element;
}

/**
 * Unified modal container shell reused by all DevDock dialogs.
 */
export function ModalShell(props: ModalShellProps) {
  return (
    <div class="modal-backdrop" onClick={props.onClose}>
      <div
        class="modal"
        style={props.width ? { width: props.width } : undefined}
        onClick={(e) => e.stopPropagation()}
      >
        <div class="modal-head">
          <h3>{props.title}</h3>
          <div class="card-actions">
            {props.headerActions}
            <button
              type="button"
              class="tb sm icon-only g"
              title="Close"
              onClick={props.onClose}
            >
              <IconClose class="ui-icon sm" />
            </button>
          </div>
        </div>

        <div class="modal-body">{props.children}</div>

        <Show when={props.footer}>
          <div class="modal-foot">{props.footer}</div>
        </Show>
      </div>
    </div>
  );
}
