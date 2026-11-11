import {
  Box,
  Button,
  Flex,
  Progress,
  ScrollArea,
  Text,
} from "@radix-ui/themes";
import { IconArrowLeft, IconChevronDown } from "@tabler/icons-react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import React, { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { useSettings } from "../../hooks/useSettings";
import { useLanguageDetector } from "../../hooks/useLanguageDetector";
import type { DownloadProgress, ModelInfo } from "../../lib/types";
import { getTranslatedModelName } from "../../lib/utils/modelTranslation";
import { RECOMMENDED_MODEL_IDS } from "../settings/asr-models/constants";
import ModelCard from "./ModelCard";
import PermissionsStep from "./steps/PermissionsStep";
import TryStep from "./steps/TryStep";
import WelcomeStep from "./steps/WelcomeStep";

enum OnboardingStep {
  Welcome = 0,
  Permissions = 1,
  ModelDownload = 2,
  TryIt = 3,
}

interface OnboardingProps {
  onModelSelected: () => void;
}

const TOTAL_STEPS = 4;

const modelSupportsSpoken = (
  model: ModelInfo,
  spokenLanguages: string[],
): boolean => {
  if (spokenLanguages.length === 0 || model.supported_languages.length === 0) {
    return true;
  }
  const modelBases = new Set(
    model.supported_languages.map((c) => c.split(/[-_]/)[0].toLowerCase()),
  );
  return spokenLanguages.some((code) =>
    modelBases.has(code.split(/[-_]/)[0].toLowerCase()),
  );
};

const Onboarding: React.FC<OnboardingProps> = ({ onModelSelected }) => {
  const { t } = useTranslation();
  const { getSetting } = useSettings();
  const detector = useLanguageDetector();
  const spokenLanguages = getSetting("spoken_languages") ?? [];

  const [currentStep, setCurrentStep] = useState<OnboardingStep>(
    OnboardingStep.Welcome,
  );
  const [availableModels, setAvailableModels] = useState<ModelInfo[]>([]);
  const [downloadingModelId, setDownloadingModelId] = useState<string | null>(
    null,
  );
  const [downloadPercent, setDownloadPercent] = useState<number>(0);
  const [selectedModelName, setSelectedModelName] = useState<string | null>(
    null,
  );
  const [error, setError] = useState<string | null>(null);
  const [showMoreModels, setShowMoreModels] = useState(false);
  const [showStep, setShowStep] = useState(true);

  const loadModels = async () => {
    try {
      const models = await invoke<ModelInfo[]>("get_available_models");
      setAvailableModels(models);
    } catch (err) {
      console.error("Failed to load models:", err);
      setError(t("onboarding.errors.loadModels"));
    }
  };

  useEffect(() => {
    void loadModels();

    const unlistenProgress = listen<DownloadProgress>(
      "model-download-progress",
      (event) => {
        setDownloadingModelId((active) => {
          if (active && event.payload.model_id === active) {
            setDownloadPercent(Math.round(event.payload.percentage));
          }
          return active;
        });
      },
    );

    return () => {
      void unlistenProgress.then((fn) => fn());
    };
  }, []);

  const transitionTo = (step: OnboardingStep) => {
    setShowStep(false);
    setTimeout(() => {
      setCurrentStep(step);
      setShowMoreModels(false);
      setTimeout(() => setShowStep(true), 40);
    }, 220);
  };

  const handleSelectModel = async (modelId: string) => {
    const model = availableModels.find((m) => m.id === modelId);
    setError(null);
    setDownloadingModelId(modelId);
    setDownloadPercent(model?.is_downloaded ? 100 : 0);

    try {
      if (!model?.is_downloaded) {
        await invoke("download_model", { modelId });
      }
      await invoke("set_active_model", { modelId });
      setSelectedModelName(model ? getTranslatedModelName(model, t) : modelId);

      // Fetch the spoken-language detector if this multilingual model needs it.
      if (model && detector.downloaded === false) {
        const uniqueLangs = new Set(
          model.supported_languages.map((l) =>
            l.split(/[-_]/)[0].toLowerCase(),
          ),
        );
        if (!model.supports_language_detection && uniqueLangs.size > 1) {
          void detector.download();
        }
      }

      setDownloadingModelId(null);
      transitionTo(OnboardingStep.TryIt);
    } catch (err) {
      console.error("Model setup failed:", err);
      setError(
        t("onboarding.errors.downloadModel", {
          error: err instanceof Error ? err.message : String(err),
        }),
      );
      setDownloadingModelId(null);
    }
  };

  const { recommendedModels, otherModels } = useMemo(() => {
    const sortByMatchAndSize = (a: ModelInfo, b: ModelInfo) => {
      const aMatch = modelSupportsSpoken(a, spokenLanguages) ? 0 : 1;
      const bMatch = modelSupportsSpoken(b, spokenLanguages) ? 0 : 1;
      if (aMatch !== bMatch) return aMatch - bMatch;
      return a.size_mb - b.size_mb;
    };

    const recommended = availableModels
      .filter((m) => RECOMMENDED_MODEL_IDS.has(m.id))
      .sort(sortByMatchAndSize);

    const others = availableModels
      .filter((m) => !RECOMMENDED_MODEL_IDS.has(m.id))
      .sort(sortByMatchAndSize);

    return { recommendedModels: recommended, otherModels: others };
  }, [availableModels, spokenLanguages]);

  const downloadingModel = availableModels.find(
    (m) => m.id === downloadingModelId,
  );

  const renderProgressIndicator = () => (
    <Flex gap="2" className="absolute top-6 left-1/2 -translate-x-1/2 z-10">
      {Array.from({ length: TOTAL_STEPS }).map((_, index) => (
        <Box
          key={index}
          className={`w-2 h-2 rounded-full transition-colors ${
            index <= currentStep ? "bg-accent" : "bg-surface/50"
          }`}
        />
      ))}
    </Flex>
  );

  const renderModelDownloadStep = () => (
    <Flex
      direction="column"
      align="center"
      justify="center"
      className="h-full w-full"
    >
      <Flex
        direction="column"
        className="w-full transition-all duration-500 ease-in-out"
        style={{
          maxWidth: 720,
          height: showMoreModels ? "calc(100% - 60px)" : "auto",
          maxHeight: showMoreModels ? "calc(100% - 60px)" : "74vh",
          marginTop: showMoreModels ? 60 : 0,
        }}
      >
        <Flex direction="column" className="px-6 pb-4 shrink-0">
          {error && (
            <Box className="bg-red-500/10 border border-red-500/20 rounded-lg p-3 mb-3 w-full">
              <Text color="red" size="2">
                {error}
              </Text>
            </Box>
          )}

          <Flex justify="between" align="center" className="w-full">
            <Flex align="center" gap="2">
              <Button
                variant="ghost"
                color="gray"
                disabled={downloadingModelId !== null}
                onClick={() => transitionTo(OnboardingStep.Permissions)}
              >
                <IconArrowLeft size={16} />
              </Button>
              <Text size="5" weight="bold">
                {t("onboarding.models.title")}
              </Text>
            </Flex>
            <Button
              variant="ghost"
              disabled={downloadingModelId !== null}
              onClick={onModelSelected}
            >
              {t("common.skip")}
            </Button>
          </Flex>

          {downloadingModelId && (
            <Box className="mt-3 rounded-lg border border-(--gray-5) bg-(--color-background) p-3 space-y-2">
              <Flex justify="between" align="center">
                <Text size="2" weight="medium">
                  {t("footer.downloadingModel", {
                    model: downloadingModel
                      ? getTranslatedModelName(downloadingModel, t)
                      : downloadingModelId,
                  })}
                </Text>
                <Text size="2" color="gray">
                  {downloadPercent}%
                </Text>
              </Flex>
              <Progress value={downloadPercent} max={100} />
            </Box>
          )}
        </Flex>

        <ScrollArea type="hover" scrollbars="vertical" className="flex-1 px-6">
          <Flex direction="column" className="pb-4">
            <Flex direction="column" gap="3" className="mb-4">
              <Text size="2" weight="medium" className="text-text/70">
                {t("onboarding.recommended")}
              </Text>
              {recommendedModels.map((model) => (
                <ModelCard
                  key={model.id}
                  model={model}
                  variant="featured"
                  disabled={downloadingModelId !== null}
                  onSelect={(id) => void handleSelectModel(id)}
                />
              ))}
            </Flex>

            {otherModels.length > 0 && (
              <Box
                className="overflow-hidden transition-all duration-500 ease-in-out"
                style={{
                  maxHeight: showMoreModels
                    ? `${otherModels.length * 100}px`
                    : "0px",
                  opacity: showMoreModels ? 1 : 0,
                }}
              >
                <Flex direction="column" gap="3" className="mb-4">
                  {otherModels.map((model) => (
                    <ModelCard
                      key={model.id}
                      model={model}
                      disabled={downloadingModelId !== null}
                      onSelect={(id) => void handleSelectModel(id)}
                    />
                  ))}
                </Flex>
              </Box>
            )}
          </Flex>
        </ScrollArea>

        {otherModels.length > 0 && (
          <Flex justify="center" className="shrink-0 py-3 px-6">
            <Button
              variant="ghost"
              size="1"
              onClick={() => setShowMoreModels(!showMoreModels)}
              className="px-3 py-1 text-text/50 hover:text-text/80"
            >
              <IconChevronDown
                size={16}
                className={`transition-transform duration-300 ${showMoreModels ? "rotate-180" : ""}`}
              />
              {!showMoreModels && (
                <Text size="1" className="ml-1">
                  {t("onboarding.models.showMore")} ({otherModels.length})
                </Text>
              )}
            </Button>
          </Flex>
        )}
      </Flex>
    </Flex>
  );

  const renderCurrentStep = () => {
    switch (currentStep) {
      case OnboardingStep.Welcome:
        return (
          <WelcomeStep
            onNext={() => transitionTo(OnboardingStep.Permissions)}
          />
        );
      case OnboardingStep.Permissions:
        return (
          <PermissionsStep
            onBack={() => transitionTo(OnboardingStep.Welcome)}
            onNext={() => transitionTo(OnboardingStep.ModelDownload)}
          />
        );
      case OnboardingStep.ModelDownload:
        return renderModelDownloadStep();
      case OnboardingStep.TryIt:
        return (
          <TryStep
            selectedModelName={selectedModelName}
            onBack={() => transitionTo(OnboardingStep.ModelDownload)}
            onFinish={onModelSelected}
          />
        );
      default:
        return null;
    }
  };

  return (
    <Flex direction="column" className="h-screen w-screen relative">
      {renderProgressIndicator()}
      <Box
        className="flex-1 h-full transition-all duration-300 ease-in-out"
        style={{
          opacity: showStep ? 1 : 0,
          transform: showStep ? "translateX(0)" : "translateX(-24px)",
        }}
      >
        {renderCurrentStep()}
      </Box>
    </Flex>
  );
};

export default Onboarding;
