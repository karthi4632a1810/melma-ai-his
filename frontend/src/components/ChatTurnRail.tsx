import React, { useState } from "react";
import { cn } from "../lib/utils";

export interface ChatTurnItem {
  id: string;
  title: string;
}

/**
 * ChatGPT-style right-side vertical user-turn navigator.
 * - Default: shows ONLY centered compact dots (no box, no card, no border).
 * - Hover / focus: smoothly reveals a transparent, scrollable list of user prompt titles.
 * - Click: smoothly scrolls directly to that user message bubble.
 */
export function ChatTurnRail({
  turns,
  activeTurnId,
  onSelect,
}: {
  turns: ChatTurnItem[];
  activeTurnId: string | null;
  onSelect: (id: string) => void;
}) {
  const [hovered, setHovered] = useState(false);

  if (turns.length === 0) return null;

  return (
    <nav
      aria-label="Conversation prompts"
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      onFocus={() => setHovered(true)}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
          setHovered(false);
        }
      }}
      className={cn(
        "pointer-events-auto absolute right-2 top-1/2 z-20 hidden -translate-y-1/2 sm:flex",
        "max-h-[62%] flex-col items-end bg-transparent",
        hovered ? "w-[235px]" : "w-6"
      )}
    >
      <div
        className={cn(
          "scroll-area flex w-full flex-col items-end gap-1.5 overflow-y-auto bg-transparent py-2 pr-1",
          hovered ? "max-h-[56vh]" : "max-h-[48vh]"
        )}
      >
        {turns.map((turn, idx) => {
          const isActive = activeTurnId === turn.id;
          const shortTitle = turn.title.replace(/\s+/g, " ").trim();
          const label = shortTitle.length > 38 ? `${shortTitle.slice(0, 38)}…` : shortTitle;
          return (
            <button
              key={turn.id}
              type="button"
              onClick={() => onSelect(turn.id)}
              title={shortTitle}
              className={cn(
                "group flex w-full items-center justify-end gap-2 bg-transparent py-0.5 text-right transition-all duration-150 focus:outline-none",
                hovered ? "px-1" : "px-0"
              )}
            >
              {hovered && (
                <span
                  className={cn(
                    "max-w-[195px] truncate bg-transparent text-[11.5px] leading-snug transition-colors drop-shadow-[0_1px_2px_rgba(255,255,255,0.9)] dark:drop-shadow-[0_1px_6px_rgba(0,0,0,0.75)]",
                    isActive
                      ? "font-semibold text-accent"
                      : "font-medium text-ink/75 group-hover:text-ink"
                  )}
                >
                  {label || `Prompt ${idx + 1}`}
                </span>
              )}
              <span
                className={cn(
                  "block shrink-0 rounded-full transition-all duration-200",
                  isActive
                    ? "h-2 w-2 bg-accent shadow-[0_0_8px_rgba(45,212,191,0.55)]"
                    : "h-1.5 w-1.5 bg-ink/35 dark:bg-white/40 group-hover:h-2 group-hover:w-2 group-hover:bg-accent/85"
                )}
              />
            </button>
          );
        })}
      </div>
    </nav>
  );
}
