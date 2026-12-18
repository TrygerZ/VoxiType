import {
  type KeyboardEvent,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import { Check, ChevronDown, Search } from "lucide-react";

import { useT } from "../../lib/i18n";
import { LANGUAGES, findLanguage, getLanguageLabel } from "../../lib/languages";

interface LanguageOption {
  value: string;
  label: string;
  code: string;
  searchText: string;
}

export interface LanguageSelectProps {
  value: string;
  onChange: (value: string) => void;
  includeAuto?: boolean;
  includeUniversal?: boolean;
  label?: string;
  disabled?: boolean;
  className?: string;
  id?: string;
  ariaLabel?: string;
}

function resolveDisplayLabel(
  value: string,
  autoLabel: string,
  universalLabel: string,
): string {
  if (value === "auto") return autoLabel;
  if (value === "all") return universalLabel;
  if (findLanguage(value)) return getLanguageLabel(value);
  return value || autoLabel;
}

export function LanguageSelect({
  value,
  onChange,
  includeAuto = false,
  includeUniversal = false,
  label,
  disabled = false,
  className = "",
  id,
  ariaLabel,
}: LanguageSelectProps) {
  const t = useT();
  const generatedId = useId();
  const controlId = id ?? generatedId;
  const labelId = `${controlId}-label`;
  const listboxId = `${controlId}-listbox`;

  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);

  const containerRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);

  const autoLabel = t("language_select.auto");
  const universalLabel = t("language_select.universal");

  const allOptions = useMemo<LanguageOption[]>(() => {
    const items: LanguageOption[] = [];
    if (includeUniversal) {
      items.push({
        value: "all",
        label: universalLabel,
        code: "ALL",
        searchText: `all universal semua ${universalLabel.toLowerCase()}`,
      });
    }
    if (includeAuto) {
      items.push({
        value: "auto",
        label: autoLabel,
        code: "AUTO",
        searchText: `auto detect deteksi otomatis ${autoLabel.toLowerCase()}`,
      });
    }
    for (const lang of LANGUAGES) {
      const display = getLanguageLabel(lang.code);
      items.push({
        value: lang.code,
        label: display,
        code: lang.code.toUpperCase(),
        searchText: `${lang.code} ${lang.name} ${lang.nativeName}`.toLowerCase(),
      });
    }
    return items;
  }, [includeAuto, includeUniversal, autoLabel, universalLabel]);

  const filteredOptions = useMemo(() => {
    const normalized = query.trim().toLowerCase();
    if (!normalized) return allOptions;
    return allOptions.filter(
      (option) =>
        option.label.toLowerCase().includes(normalized) ||
        option.searchText.includes(normalized),
    );
  }, [allOptions, query]);

  useEffect(() => {
    if (!open) return;
    searchInputRef.current?.focus();
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const handlePointerDown = (event: MouseEvent) => {
      if (
        containerRef.current &&
        event.target instanceof Node &&
        !containerRef.current.contains(event.target)
      ) {
        setOpen(false);
      }
    };
    document.addEventListener("mousedown", handlePointerDown);
    return () => document.removeEventListener("mousedown", handlePointerDown);
  }, [open]);

  const openMenu = () => {
    if (disabled) return;
    const currentIndex = allOptions.findIndex((o) => o.value === value);
    setQuery("");
    setActiveIndex(currentIndex >= 0 ? currentIndex : 0);
    setOpen(true);
  };

  const closeMenu = (restoreFocus = false) => {
    setOpen(false);
    if (restoreFocus) {
      triggerRef.current?.focus();
    }
  };

  const selectOption = (optionValue: string) => {
    onChange(optionValue);
    closeMenu(true);
  };

  const handleTriggerKeyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (disabled) return;
    if (
      event.key === "ArrowDown" ||
      event.key === "ArrowUp" ||
      event.key === "Enter" ||
      event.key === " "
    ) {
      event.preventDefault();
      if (!open) openMenu();
    } else if (event.key === "Escape" && open) {
      event.preventDefault();
      closeMenu(true);
    }
  };

  const handleSearchKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    const count = filteredOptions.length;
    if (event.key === "Escape") {
      event.preventDefault();
      closeMenu(true);
      return;
    }
    if (event.key === "ArrowDown") {
      event.preventDefault();
      if (count > 0) setActiveIndex((prev) => Math.min(prev + 1, count - 1));
      return;
    }
    if (event.key === "ArrowUp") {
      event.preventDefault();
      if (count > 0) setActiveIndex((prev) => Math.max(prev - 1, 0));
      return;
    }
    if (event.key === "Home") {
      event.preventDefault();
      if (count > 0) setActiveIndex(0);
      return;
    }
    if (event.key === "End") {
      event.preventDefault();
      if (count > 0) setActiveIndex(count - 1);
      return;
    }
    if (event.key === "Enter") {
      event.preventDefault();
      const target = filteredOptions[activeIndex] ?? filteredOptions[0];
      if (target) {
        selectOption(target.value);
      }
    }
  };

  const displayLabel = resolveDisplayLabel(value, autoLabel, universalLabel);

  return (
    <div ref={containerRef} className={`relative flex flex-col gap-1.5 ${className}`}>
      {label && (
        <span
          id={labelId}
          className="text-xs font-medium text-vx-text-secondary"
        >
          {label}
        </span>
      )}
      <button
        ref={triggerRef}
        id={controlId}
        type="button"
        role="combobox"
        disabled={disabled}
        aria-expanded={open}
        aria-controls={listboxId}
        aria-haspopup="listbox"
        aria-labelledby={label ? labelId : undefined}
        aria-label={!label ? ariaLabel : undefined}
        onClick={() => (open ? closeMenu(false) : openMenu())}
        onKeyDown={handleTriggerKeyDown}
        className="w-full flex items-center justify-between gap-2 rounded-[8px] bg-vx-bg-subtle border border-vx-border-default px-3 py-2 text-left text-[13px] leading-[18px] text-vx-text-primary transition-[border-color,box-shadow] duration-[120ms] ease-[var(--ease-vx-out)] focus:outline-none focus-visible:ring-2 focus-visible:ring-vx-accent-ember disabled:cursor-not-allowed disabled:opacity-50"
      >
        <span className="truncate">{displayLabel}</span>
        <ChevronDown
          className={`h-4 w-4 shrink-0 text-vx-text-muted transition-transform duration-[180ms] motion-reduce:transition-none ${open ? "rotate-180" : ""}`}
        />
      </button>

      {open && (
        <div className="absolute left-0 right-0 top-full z-40 mt-1 rounded-[10px] border border-vx-border-default bg-vx-bg-elevated p-1 shadow-vx-dock">
          <div className="relative px-1 pt-1 pb-1.5">
            <Search className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-vx-text-muted" />
            <input
              ref={searchInputRef}
              type="text"
              role="textbox"
              value={query}
              onChange={(event) => {
                setQuery(event.target.value);
                setActiveIndex(0);
              }}
              onKeyDown={handleSearchKeyDown}
              placeholder={t("language_select.search_placeholder")}
              aria-label={t("language_select.search_placeholder")}
              className="w-full rounded-[6px] border border-vx-border-subtle bg-vx-bg-subtle py-1.5 pl-8 pr-2.5 text-xs text-vx-text-primary placeholder:text-vx-text-muted focus:border-vx-accent-ember focus:outline-none"
            />
          </div>
          <ul
            id={listboxId}
            role="listbox"
            className="max-h-60 overflow-y-auto"
          >
            {filteredOptions.length === 0 ? (
              <li className="px-2.5 py-2 text-xs text-vx-text-muted">
                {t("language_select.no_results")}
              </li>
            ) : (
              filteredOptions.map((option, index) => {
                const isSelected = option.value === value;
                const isActive = index === activeIndex;
                return (
                  <li
                    key={option.value}
                    role="option"
                    aria-selected={isSelected}
                    onMouseEnter={() => setActiveIndex(index)}
                    onMouseDown={(event) => {
                      event.preventDefault();
                      selectOption(option.value);
                    }}
                    className={`flex cursor-pointer items-center justify-between gap-2 rounded-[6px] px-2.5 py-1.5 text-xs transition-colors ${
                      isActive
                        ? "bg-vx-accent-ember-soft/60 text-vx-text-primary"
                        : "text-vx-text-primary hover:bg-vx-bg-subtle"
                    }`}
                  >
                    <span className="truncate">{option.label}</span>
                    <span className="inline-flex shrink-0 items-center gap-1.5 font-mono text-[10px] text-vx-text-muted">
                      {option.code}
                      {isSelected && (
                        <Check className="h-3.5 w-3.5 text-vx-accent-ember" />
                      )}
                    </span>
                  </li>
                );
              })
            )}
          </ul>
        </div>
      )}
    </div>
  );
}
