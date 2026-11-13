import { Box, Button, Flex, Text } from "@radix-ui/themes";
import {
  IconArrowLeft,
  IconArrowRight,
  IconCheck,
  IconKeyboard,
  IconMicrophone,
} from "@tabler/icons-react";
import { invoke } from "@tauri-apps/api/core";
import React, { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

interface PermissionsStepProps {
  onBack: () => void;
  onNext: () => void;
}

interface PermissionStatus {
  microphone: boolean | null;
  accessibility: boolean | null;
}

const PermissionsStep: React.FC<PermissionsStepProps> = ({
  onBack,
  onNext,
}) => {
  const { t } = useTranslation();
  const [permissions, setPermissions] = useState<PermissionStatus>({
    microphone: null,
    accessibility: null,
  });
  const [requesting, setRequesting] = useState<string | null>(null);

  const checkPermissions = useCallback(async () => {
    try {
      const [mic, acc] = await Promise.all([
        invoke<boolean>("plugin:macos-permissions|check_permission", {
          permission: "Microphone",
        }),
        invoke<boolean>("plugin:macos-permissions|check_permission", {
          permission: "Accessibility",
        }),
      ]);
      setPermissions({ microphone: mic, accessibility: acc });
      if (acc) {
        void invoke("initialize_shortcuts").catch(() => {});
      }
    } catch (err) {
      console.error("Failed to check permissions:", err);
    }
  }, []);

  useEffect(() => {
    void checkPermissions();

    const onFocus = () => {
      void checkPermissions();
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [checkPermissions]);

  // Poll briefly while waiting for the user to approve either permission.
  useEffect(() => {
    if (permissions.microphone && permissions.accessibility) return;
    if (permissions.microphone === null && permissions.accessibility === null) {
      return;
    }
    const timer = window.setInterval(() => {
      void checkPermissions();
    }, 1200);
    return () => window.clearInterval(timer);
  }, [permissions.microphone, permissions.accessibility, checkPermissions]);

  const requestMicrophone = async () => {
    setRequesting("microphone");
    try {
      if (permissions.microphone === false) {
        await invoke("reset_macos_permission", {
          permission: "microphone",
        }).catch(() => {});
      }
      const granted = await invoke<boolean>(
        "plugin:macos-permissions|request_permission",
        { permission: "Microphone" },
      );
      setPermissions((prev) => ({ ...prev, microphone: granted }));
    } catch (err) {
      console.error("Failed to request microphone permission:", err);
    } finally {
      setRequesting(null);
    }
  };

  const requestAccessibility = async () => {
    setRequesting("accessibility");
    try {
      if (permissions.accessibility === false) {
        await invoke("reset_macos_permission", {
          permission: "accessibility",
        }).catch(() => {});
      }
      const granted = await invoke<boolean>(
        "plugin:macos-permissions|request_permission",
        { permission: "Accessibility" },
      );
      setPermissions((prev) => ({ ...prev, accessibility: granted }));
      if (granted) {
        void invoke("initialize_shortcuts").catch(() => {});
      }
    } catch (err) {
      console.error("Failed to request accessibility permission:", err);
    } finally {
      setRequesting(null);
    }
  };

  const microphoneGranted = permissions.microphone === true;
  const isDevMode = permissions.microphone === null;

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
        <Flex direction="column" gap="1">
          <Text size="5" weight="bold">
            {t("onboarding.welcome.permissionsTitle")}
          </Text>
          <Text size="2" color="gray">
            {t("onboarding.permissions.subtitle")}
          </Text>
        </Flex>

        {/* Microphone Permission */}
        <Box className="p-4 rounded-xl border border-(--gray-5) bg-(--color-background)">
          <Flex justify="between" align="start" gap="4">
            <Flex gap="3" align="start" className="flex-1">
              <Box
                className={`p-2 rounded-lg ${permissions.microphone ? "bg-green-500/10" : "bg-accent/10"}`}
              >
                {permissions.microphone ? (
                  <IconCheck size={22} className="text-green-500" />
                ) : (
                  <IconMicrophone size={22} className="text-accent" />
                )}
              </Box>
              <Flex direction="column" gap="1">
                <Text size="3" weight="medium">
                  {t("onboarding.microphone.title")}
                </Text>
                <Text size="2" color="gray">
                  {t("onboarding.microphone.shortDesc")}
                </Text>
              </Flex>
            </Flex>
            {permissions.microphone ? (
              <Text size="2" className="text-green-500 shrink-0">
                {t("common.granted")}
              </Text>
            ) : (
              <Button
                size="2"
                variant="soft"
                onClick={requestMicrophone}
                disabled={requesting === "microphone"}
                className="shrink-0"
              >
                {requesting === "microphone"
                  ? t("common.requesting")
                  : t("common.authorize")}
              </Button>
            )}
          </Flex>
        </Box>

        {/* Accessibility Permission */}
        <Box className="p-4 rounded-xl border border-(--gray-5) bg-(--color-background)">
          <Flex justify="between" align="start" gap="4">
            <Flex gap="3" align="start" className="flex-1">
              <Box
                className={`p-2 rounded-lg ${permissions.accessibility ? "bg-green-500/10" : "bg-blue-500/10"}`}
              >
                {permissions.accessibility ? (
                  <IconCheck size={22} className="text-green-500" />
                ) : (
                  <IconKeyboard size={22} className="text-blue-500" />
                )}
              </Box>
              <Flex direction="column" gap="1">
                <Text size="3" weight="medium">
                  {t("onboarding.accessibility.title")}
                </Text>
                <Flex direction="column" gap="1" className="mt-1">
                  <Text size="1" color="gray">
                    • {t("onboarding.accessibility.feature1")}
                  </Text>
                  <Text size="1" color="gray">
                    • {t("onboarding.accessibility.feature2")}
                  </Text>
                  <Text size="1" color="gray">
                    • {t("onboarding.accessibility.feature3")}
                  </Text>
                </Flex>
                {!permissions.accessibility && (
                  <Text size="1" className="text-amber-500 mt-1">
                    {t("onboarding.accessibility.noteImpact")}
                  </Text>
                )}
              </Flex>
            </Flex>
            {permissions.accessibility ? (
              <Text size="2" className="text-green-500 shrink-0">
                {t("common.granted")}
              </Text>
            ) : (
              <Button
                size="2"
                variant="soft"
                onClick={requestAccessibility}
                disabled={requesting === "accessibility"}
                className="shrink-0"
              >
                {requesting === "accessibility"
                  ? t("common.requesting")
                  : t("common.authorize")}
              </Button>
            )}
          </Flex>
        </Box>

        {!permissions.accessibility && (
          <Flex direction="column" gap="1">
            <Text size="1" weight="medium" color="gray">
              {t("onboarding.accessibility.stepsTitle")}
            </Text>
            <Text size="1" color="gray">
              1. {t("onboarding.accessibility.step1")}
            </Text>
            <Text size="1" color="gray">
              2. {t("onboarding.accessibility.step2")}
            </Text>
            <Text size="1" color="gray">
              3. {t("onboarding.accessibility.step3")}
            </Text>
          </Flex>
        )}

        <Flex align="center" gap="3" className="pt-2">
          <Button variant="soft" color="gray" size="3" onClick={onBack}>
            <IconArrowLeft size={16} />
            {t("common.back")}
          </Button>
          {microphoneGranted ? (
            <Button size="3" onClick={onNext} className="flex-1">
              {t("onboarding.welcome.continue")}
              <IconArrowRight size={18} />
            </Button>
          ) : isDevMode ? (
            <Button size="3" variant="soft" onClick={onNext} className="flex-1">
              {t("onboarding.welcome.skipDev")}
            </Button>
          ) : (
            <Button size="3" disabled className="flex-1">
              {t("onboarding.microphone.grantFirst")}
            </Button>
          )}
        </Flex>
      </Flex>
    </Flex>
  );
};

export default PermissionsStep;
