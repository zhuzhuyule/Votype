import { IconButton, Text, Tooltip } from "@radix-ui/themes";
import { IconHelpCircle } from "@tabler/icons-react";
import React from "react";

interface TooltipIconProps {
  text: string;
  description: string;
  tooltipPosition?: "top" | "bottom";
  className?: string;
}

export const TooltipIcon: React.FC<TooltipIconProps> = React.memo(
  ({ text, description, tooltipPosition = "top", className = "" }) => (
    <Tooltip
      content={
        <Text size="2" className="leading-relaxed text-center">
          {description}
        </Text>
      }
      delayDuration={200}
      side={tooltipPosition}
      sideOffset={8}
    >
      <IconButton
        type="button"
        size="1"
        variant="ghost"
        color="gray"
        className={`w-4 h-4 p-0 text-mid-gray hover:text-logo-primary transition-colors duration-200 focus:ring-2 focus:ring-logo-primary focus:ring-offset-1 rounded ${className}`}
        aria-label={`${text}: ${description}`}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.currentTarget.blur();
          }
        }}
      >
        <IconHelpCircle width={16} height={16} />
      </IconButton>
    </Tooltip>
  ),
);
