import { Box, Flex, SegmentedControl } from "@radix-ui/themes";
import { IconBrain, IconMicrophone } from "@tabler/icons-react";
import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { AsrModelsSettings } from "./asr-models/AsrModelsSettings";
import { AsrActiveEngineBar } from "./models/ActiveEnginesOverview";
import { ModelsConfiguration } from "./post-processing/ModelsConfiguration";

type ModelsWorkbenchTab = "asr" | "llm";

const PENDING_TAB_KEY = "votype:pending-models-tab";

function readPendingModelsTab(): ModelsWorkbenchTab | null {
  try {
    const pending = window.sessionStorage.getItem(PENDING_TAB_KEY);
    if (pending === "asr" || pending === "llm") {
      return pending;
    }
  } catch {
    // Ignore storage restrictions
  }
  return null;
}

export const ModelsSettings: React.FC = () => {
  const { t } = useTranslation();
  const [activeTab, setActiveTab] = useState<ModelsWorkbenchTab>(
    () => readPendingModelsTab() ?? "llm",
  );

  useEffect(() => {
    const pending = readPendingModelsTab();
    if (pending) {
      setActiveTab(pending);
      try {
        window.sessionStorage.removeItem(PENDING_TAB_KEY);
      } catch {
        // Ignore storage restrictions
      }
    }

    const handleNavigateTab = (event: Event) => {
      const detail = (event as CustomEvent<string>).detail;
      if (detail === "asr" || detail === "llm") {
        setActiveTab(detail);
        try {
          window.sessionStorage.removeItem(PENDING_TAB_KEY);
        } catch {
          // Ignore storage restrictions
        }
      }
    };

    window.addEventListener("votype:navigate-models-tab", handleNavigateTab);
    return () => {
      window.removeEventListener(
        "votype:navigate-models-tab",
        handleNavigateTab,
      );
    };
  }, []);

  return (
    <Box className="w-full max-w-5xl mx-auto space-y-4">
      <Flex align="center">
        <SegmentedControl.Root
          size="2"
          value={activeTab}
          onValueChange={(value) => {
            if (value === "asr" || value === "llm") {
              setActiveTab(value);
            }
          }}
        >
          <SegmentedControl.Item value="llm" className="cursor-pointer">
            <Flex align="center" gap="2">
              <IconBrain size={15} className="shrink-0" />
              <span>
                {t(
                  "settings.modelsWorkbench.tabs.llm",
                  "Text Processing (LLM)",
                )}
              </span>
            </Flex>
          </SegmentedControl.Item>
          <SegmentedControl.Item value="asr" className="cursor-pointer">
            <Flex align="center" gap="2">
              <IconMicrophone size={15} className="shrink-0" />
              <span>
                {t(
                  "settings.modelsWorkbench.tabs.asr",
                  "Speech Recognition (ASR)",
                )}
              </span>
            </Flex>
          </SegmentedControl.Item>
        </SegmentedControl.Root>
      </Flex>

      {activeTab === "asr" ? (
        <Box key="asr" className="space-y-4 animate-fade-in-up">
          <AsrActiveEngineBar />
          <AsrModelsSettings
            className="max-w-5xl"
            hideHeader={true}
            hideQuickSettings={true}
          />
        </Box>
      ) : (
        <Box key="llm" className="animate-fade-in-up">
          <ModelsConfiguration />
        </Box>
      )}
    </Box>
  );
};
