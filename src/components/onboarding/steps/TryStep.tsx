import { Badge, Box, Button, Flex, Text, TextArea } from "@radix-ui/themes";
import { IconArrowLeft, IconCheck, IconSparkles } from "@tabler/icons-react";
import { invoke } from "@tauri-apps/api/core";
import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useSettings } from "../../../hooks/useSettings";

interface TryStepProps {
  selectedModelName: string | null;
  onBack: () => void;
  onFinish: () => void;
}

const TryStep: React.FC<TryStepProps> = ({
  selectedModelName,
  onBack,
  onFinish,
}) => {
  const { t } = useTranslation();
  const { settings } = useSettings();
  const [practiceText, setPracticeText] = useState("");

  useEffect(() => {
    void invoke("initialize_shortcuts").catch((err) => {
      console.warn("Failed to initialize shortcuts on TryStep:", err);
    });
  }, []);

  const shortcutBinding =
    settings?.bindings?.transcribe?.current_binding ||
    settings?.bindings?.transcribe?.default_binding ||
    "option+space";

  return (
    <Flex
      direction="column"
      align="center"
      justify="center"
      className="h-full w-full px-8"
    >
      <Flex
        direction="column"
        gap="5"
        className="w-full"
        style={{ maxWidth: 560 }}
      >
        <Flex direction="column" gap="2" align="center">
          <Box className="p-3 rounded-full bg-green-500/10 text-green-500">
            <IconSparkles size={26} />
          </Box>
          <Text size="6" weight="bold" align="center">
            {t("onboarding.tryIt.title")}
          </Text>
          <Text size="2" color="gray" align="center">
            {t("onboarding.tryIt.description")}
          </Text>
          {selectedModelName && (
            <Badge color="green" variant="soft" size="2">
              <IconCheck size={13} />
              {selectedModelName}
            </Badge>
          )}
        </Flex>

        <Box className="rounded-xl border border-(--gray-5) bg-(--color-background) p-4 space-y-3">
          <Flex justify="between" align="center">
            <Text size="2" weight="medium">
              {t("onboarding.tryIt.hotkeyLabel")}
            </Text>
            <Badge size="2" variant="surface" color="gray">
              {shortcutBinding}
            </Badge>
          </Flex>
          <TextArea
            size="3"
            rows={4}
            value={practiceText}
            onChange={(e) => setPracticeText(e.target.value)}
            placeholder={t("onboarding.tryIt.placeholder")}
          />
        </Box>

        <Flex align="center" gap="3">
          <Button variant="soft" color="gray" size="3" onClick={onBack}>
            <IconArrowLeft size={16} />
            {t("common.back")}
          </Button>
          <Button size="3" onClick={onFinish} className="flex-1">
            {t("onboarding.tryIt.finish")}
          </Button>
        </Flex>
      </Flex>
    </Flex>
  );
};

export default TryStep;
