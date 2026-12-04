using System;
using System.Collections.Generic;
using System.Globalization;
using Avalonia.Automation;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Host.Com;
using Avalonia.Input;
using Avalonia.Media;
using Avalonia.UnitTests;
using Xunit;

namespace Avalonia.Host.Tests;

public class LocalizationHostTests
{
    [Fact]
    public void Culture_abi_reads_sets_and_validates_cultures()
    {
        var originalCulture = CultureInfo.CurrentCulture;
        var originalUiCulture = CultureInfo.CurrentUICulture;
        var originalDefaultCulture = CultureInfo.DefaultThreadCurrentCulture;
        var originalDefaultUiCulture = CultureInfo.DefaultThreadCurrentUICulture;
        try
        {
            using var app = UnitTestApplication.Start(TestServices.StyledWindow);
            var host = new AvnApplication();

            Assert.Equal(HResults.S_OK, host.GetSystemCulture(out var systemCulture));
            Assert.NotNull(systemCulture);

            Assert.Equal(HResults.S_OK, host.SetCurrentCulture("fr-FR", null));
            Assert.Equal(HResults.S_OK, host.GetCurrentCulture(out var current));
            Assert.Equal(HResults.S_OK, host.GetCurrentUICulture(out var currentUi));
            Assert.Equal("fr-FR", current);
            Assert.Equal("fr-FR", currentUi);
            Assert.Equal("fr-FR", CultureInfo.CurrentCulture.Name);
            Assert.Equal("fr-FR", CultureInfo.CurrentUICulture.Name);

            Assert.Equal(HResults.S_OK, host.SetCurrentCulture("fr_CA", "en-US"));
            Assert.Equal(HResults.S_OK, host.GetCurrentCulture(out current));
            Assert.Equal(HResults.S_OK, host.GetCurrentUICulture(out currentUi));
            Assert.Equal("fr-CA", current);
            Assert.Equal("en-US", currentUi);

            Assert.Equal(HResults.E_POINTER, host.SetCurrentCulture(null, null));
            Assert.Equal(HResults.E_INVALIDARG, host.SetCurrentCulture("   ", null));
            Assert.Equal(HResults.E_INVALIDARG, host.SetCurrentCulture("fr\0FR", null));
            Assert.Equal(HResults.E_INVALIDARG, host.SetCurrentCulture("fr-FR", "   "));
            Assert.Equal(HResults.E_INVALIDARG, host.SetCurrentCulture("fr/FR", null));
        }
        finally
        {
            CultureInfo.DefaultThreadCurrentCulture = originalDefaultCulture;
            CultureInfo.DefaultThreadCurrentUICulture = originalDefaultUiCulture;
            CultureInfo.CurrentCulture = originalCulture;
            CultureInfo.CurrentUICulture = originalUiCulture;
        }
    }

    [Fact]
    public void NumericUpDown_uses_active_french_culture_while_abi_wire_stays_invariant()
    {
        var originalCulture = CultureInfo.CurrentCulture;
        var originalUiCulture = CultureInfo.CurrentUICulture;
        var originalDefaultCulture = CultureInfo.DefaultThreadCurrentCulture;
        var originalDefaultUiCulture = CultureInfo.DefaultThreadCurrentUICulture;
        try
        {
            using var app = UnitTestApplication.Start(TestServices.StyledWindow);
            var host = new AvnApplication();

            // Start in en-US so NumericUpDown's static default cannot mask a broken culture switch.
            Assert.Equal(HResults.S_OK, host.SetCurrentCulture("en-US", null));

            var factory = new AvnControlFactory();
            Assert.Equal(HResults.S_OK, factory.CreateWindow(out var winCom));
            Assert.NotNull(winCom);
            var window = Assert.IsType<Window>(ProjectionRuntime.Unwrap((IAvnControl)winCom));
            Assert.Equal(HResults.S_OK, factory.CreateNumericUpDown(out var nudCom));
            Assert.NotNull(nudCom);
            var nud = Assert.IsType<NumericUpDown>(ProjectionRuntime.Unwrap((IAvnControl)nudCom));
            window.Content = nud;
            window.Show();
            try
            {
                Assert.Equal(HResults.S_OK, nudCom.SetValue("1.5"));
                Assert.Equal(1.5m, nud.Value);
                Assert.Equal("1.5", nud.Text);

                // Live switch to fr-FR updates the already-mounted NumericUpDown and parses comma decimals.
                Assert.Equal(HResults.S_OK, host.SetCurrentCulture("fr-FR", null));
                Assert.Equal("1,5", nud.Text);

                Assert.Equal(HResults.S_OK, nudCom.SetText("3,25"));
                Assert.Equal(3.25m, nud.Value);

                // ABI value transport remains strictly CultureInfo.InvariantCulture.
                Assert.Equal(HResults.S_OK, nudCom.GetValue(out var wireValue));
                Assert.Equal("3.25", wireValue);

                Assert.Equal(HResults.S_OK, nudCom.SetValue("2.75"));
                Assert.Equal(2.75m, nud.Value);
                Assert.Equal("2,75", nud.Text);

                // Live switch back to en-US re-formats to dot decimals.
                Assert.Equal(HResults.S_OK, host.SetCurrentCulture("en-US", null));
                Assert.Equal("2.75", nud.Text);
            }
            finally
            {
                window.Close();
            }
        }
        finally
        {
            CultureInfo.DefaultThreadCurrentCulture = originalDefaultCulture;
            CultureInfo.DefaultThreadCurrentUICulture = originalDefaultUiCulture;
            CultureInfo.CurrentCulture = originalCulture;
            CultureInfo.CurrentUICulture = originalUiCulture;
        }
    }

    [Fact]
    public void Application_resource_setter_overrides_and_removes_fluent_chrome_strings()
    {
        using var app = UnitTestApplication.Start(TestServices.StyledWindow);
        var host = new AvnApplication();

        Assert.Equal(HResults.E_POINTER, host.SetApplicationResource(null, AvnVariant.FromObject("Couper")));
        Assert.Equal(HResults.E_INVALIDARG, host.SetApplicationResource("  ", AvnVariant.FromObject("Couper")));

        Assert.Equal(
            HResults.S_OK,
            host.SetApplicationResource("StringTextFlyoutCutText", AvnVariant.FromObject("Couper")));
        Assert.Equal(
            HResults.S_OK,
            host.TryGetResource("StringTextFlyoutCutText", 0, out var found, out var value));
        Assert.Equal(1, found);
        Assert.NotNull(value);
        Assert.Equal(HResults.S_OK, value.GetString(out var text));
        Assert.Equal("Couper", text);

        // Passing Variant::None removes the application override, restoring FluentTheme's default ("Cut").
        Assert.Equal(HResults.S_OK, host.SetApplicationResource("StringTextFlyoutCutText", default));
        Assert.Equal(
            HResults.S_OK,
            host.TryGetResource("StringTextFlyoutCutText", 0, out found, out var restored));
        Assert.Equal(1, found);
        Assert.NotNull(restored);
        Assert.Equal(HResults.S_OK, restored.GetString(out var restoredText));
        Assert.Equal("Cut", restoredText);

        // Custom app resource key is removed completely.
        Assert.Equal(
            HResults.S_OK,
            host.SetApplicationResource("AppCustomLocalizedKey", AvnVariant.FromObject("Bonjour")));
        Assert.Equal(
            HResults.S_OK,
            host.TryGetResource("AppCustomLocalizedKey", 0, out found, out _));
        Assert.Equal(1, found);
        Assert.Equal(HResults.S_OK, host.SetApplicationResource("AppCustomLocalizedKey", default));
        Assert.Equal(
            HResults.S_OK,
            host.TryGetResource("AppCustomLocalizedKey", 0, out found, out _));
        Assert.Equal(0, found);
    }

    [Fact]
    public void AccessText_AutomationProperties_and_FlowDirection_round_trip_through_projection()
    {
        using var app = UnitTestApplication.Start(TestServices.StyledWindow);
        var factory = new AvnControlFactory();

        // AccessText parses '_' mnemonic into AccessKey.
        Assert.Equal(HResults.S_OK, factory.CreateAccessText(out var accessCom));
        Assert.NotNull(accessCom);
        Assert.Equal(HResults.S_OK, accessCom.SetText("_Enregistrer"));
        Assert.Equal(HResults.S_OK, accessCom.GetAccessKey(out var accessKey));
        Assert.Equal("E", accessKey);
        Assert.Equal(HResults.S_OK, accessCom.SetShowAccessKey(1));
        Assert.Equal(HResults.S_OK, accessCom.GetShowAccessKey(out var showAccessKey));
        Assert.Equal(1, showAccessKey);

        // AutomationProperties static attached owner works on any Control.
        Assert.Equal(HResults.S_OK, factory.CreateButton(out var buttonCom));
        Assert.NotNull(buttonCom);
        Assert.Equal(HResults.S_OK, factory.GetAutomationPropertiesStatics(out var autoStatics));
        Assert.NotNull(autoStatics);

        Assert.Equal(HResults.S_OK, autoStatics.GetName((IAvnControl)buttonCom, out var initialName));
        Assert.Null(initialName);
        Assert.Equal(HResults.S_OK, autoStatics.SetName((IAvnControl)buttonCom, "Capturer l'écran"));
        Assert.Equal(HResults.S_OK, autoStatics.GetName((IAvnControl)buttonCom, out var name));
        Assert.Equal("Capturer l'écran", name);

        Assert.Equal(HResults.S_OK, autoStatics.SetHelpText((IAvnControl)buttonCom, "Démarre une capture"));
        Assert.Equal(HResults.S_OK, autoStatics.GetHelpText((IAvnControl)buttonCom, out var help));
        Assert.Equal("Démarre une capture", help);

        Assert.Equal(
            HResults.S_OK,
            autoStatics.SetAccessibilityView((IAvnControl)buttonCom, (int)AccessibilityView.Control));
        Assert.Equal(
            HResults.S_OK,
            autoStatics.GetAccessibilityView((IAvnControl)buttonCom, out var view));
        Assert.Equal((int)AccessibilityView.Control, view);

        // FlowDirection projects on Control (and inherits to descendants).
        var button = Assert.IsType<Button>(ProjectionRuntime.Unwrap((IAvnControl)buttonCom));
        Assert.Equal(HResults.S_OK, buttonCom.SetFlowDirection((int)FlowDirection.RightToLeft));
        Assert.Equal(FlowDirection.RightToLeft, button.FlowDirection);
        Assert.Equal(HResults.S_OK, buttonCom.GetFlowDirection(out var dir));
        Assert.Equal((int)FlowDirection.RightToLeft, dir);
    }

    [Fact]
    public void StyleSheet_supports_flowDirection_and_fontFamily_setters()
    {
        using var app = UnitTestApplication.Start(TestServices.StyledWindow);
        var host = new AvnApplication();
        var factory = new AvnControlFactory();
        Assert.Equal(HResults.S_OK, factory.CreateStackPanel(out var panelCom));
        Assert.Equal(HResults.S_OK, factory.CreateTextBlock(out var tbCom));
        var panel = Assert.IsType<StackPanel>(ProjectionRuntime.Unwrap((IAvnControl)panelCom!));
        var tb = Assert.IsType<TextBlock>(ProjectionRuntime.Unwrap((IAvnControl)tbCom!));
        panel.Children.Add(tb);
        var root = new TestRoot { Child = panel };

        const string json = """
        {
          "rules": [
            {
              "target": "TextBlock",
              "setters": [
                { "prop": "flowDirection", "value": 1 },
                { "prop": "fontFamily", "value": "Inter, Arial" }
              ]
            }
          ]
        }
        """;

        Assert.Equal(HResults.S_OK, host.ApplyStyles((IAvnControl)panelCom!, json, out var handle));
        root.Measure(Size.Infinity);
        Assert.Equal(FlowDirection.RightToLeft, tb.FlowDirection);
        Assert.Equal(FontFamily.Parse("Inter, Arial"), tb.FontFamily);
        Assert.Equal(HResults.S_OK, host.RemoveStyles(handle));
    }

    [Fact]
    public void PixelSurface_forwards_physical_key_and_key_symbol()
    {
        using var app = UnitTestApplication.Start(TestServices.StyledWindow);
        var host = new AvnApplication();
        var recorded = new List<(int Kind, int Key, int PhysicalKey, int Modifiers, string? Symbol)>();
        var handler = new RecordingSurfaceHandler(recorded);

        Assert.Equal(HResults.S_OK, host.CreatePixelSurface(handler, out var surface));
        Assert.NotNull(surface);
        Assert.Equal(HResults.S_OK, surface.GetControl(out var ctrlCom));
        var control = Assert.IsType<RustPixelSurface>(ProjectionRuntime.Unwrap(ctrlCom!));

        var args = new KeyEventArgs
        {
            RoutedEvent = InputElement.KeyDownEvent,
            Key = Key.D2,
            PhysicalKey = PhysicalKey.Digit2,
            KeyModifiers = KeyModifiers.Control,
            KeySymbol = "é",
        };
        control.RaiseEvent(args);

        var ev = Assert.Single(recorded);
        Assert.Equal((0, (int)Key.D2, (int)PhysicalKey.Digit2, (int)KeyModifiers.Control, "é"), ev);
        Assert.True(args.Handled);
    }

    private sealed class RecordingSurfaceHandler(
        List<(int Kind, int Key, int PhysicalKey, int Modifiers, string? Symbol)> log)
        : IAvnPixelSurfaceHandler
    {
        public int OnPointer(int kind, double x, double y, int button, int buttons, int modifiers, int clickCount, double deltaX, double deltaY, out int handled)
        {
            handled = 0;
            return HResults.S_OK;
        }

        public int OnKey(int kind, int key, int physicalKey, int modifiers, string? keySymbol, out int handled)
        {
            log.Add((kind, key, physicalKey, modifiers, keySymbol));
            handled = 1;
            return HResults.S_OK;
        }

        public int OnTextInput(string? text, out int handled)
        {
            handled = 0;
            return HResults.S_OK;
        }

        public int OnResize(double width, double height, double scaling) => HResults.S_OK;
    }
}
