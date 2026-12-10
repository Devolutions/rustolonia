using System;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.Marshalling;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Host.Com;
using Avalonia.Input;
using Avalonia.UnitTests;
using Xunit;

namespace Avalonia.Host.Tests;

/// <summary>
/// Text content crosses the ABI as a <see cref="TextBlock"/>, and Avalonia reads an item's text
/// from <see cref="TextSearch"/>.Text before falling back to <c>Content.ToString()</c>. These tests
/// build combo box items the way the Rust bindings do (a TextBlock as content, and the same text as
/// <c>TextSearch.Text</c> through <see cref="IAvnTextSearchStatics"/>) and check the editable text
/// and type-ahead search.
/// </summary>
public unsafe class TextSearchComTests
{
    private static readonly StrategyBasedComWrappers s_wrappers = new();
    private static readonly string[] s_labels = ["First", "Second", "Third"];

    [Fact]
    public void Text_search_text_round_trips_through_the_statics()
    {
        using var app = UnitTestApplication.Start(TestServices.StyledWindow);
        var factory = new AvnControlFactory();
        Assert.Equal(0, factory.CreateComboBoxItem(out var projected));
        Assert.Equal(0, factory.GetTextSearchStatics(out var projectedStatics));
        Assert.NotNull(projected);
        Assert.NotNull(projectedStatics);

        Through<IAvnTextSearchStatics>(projectedStatics, statics =>
            Through<IAvnControl>(projected, target =>
            {
                Assert.Equal(0, statics.GetText(target, out var initial));
                Assert.Null(initial);
                Assert.Equal(0, statics.SetText(target, "Item"));
                Assert.Equal(0, statics.GetText(target, out var value));
                Assert.Equal("Item", value);
            }));

        Assert.Equal("Item", TextSearch.GetText(Target<ComboBoxItem>(projected)));
    }

    [Fact]
    public void Editable_combo_box_shows_the_text_search_text_of_the_selected_item()
    {
        using var app = UnitTestApplication.Start(TestServices.StyledWindow);
        var factory = new AvnControlFactory();
        Assert.Equal(0, factory.CreateComboBox(out var projectedCombo));
        Assert.NotNull(projectedCombo);
        var items = AddTextItems(factory, projectedCombo, withTextSearchText: false);
        var combo = Target<ComboBox>(projectedCombo);

        Through<IAvnComboBox>(projectedCombo, projected =>
        {
            Assert.Equal(0, projected.SetIsEditable(1));
            Assert.Equal(0, projected.SetSelectedIndex(1));
        });
        // Without TextSearch.Text, Avalonia falls back to the TextBlock's type name.
        Assert.Equal(typeof(TextBlock).FullName, combo.Text);

        SetTextSearchText(factory, items);
        Through<IAvnComboBox>(projectedCombo, projected =>
        {
            Assert.Equal(0, projected.SetSelectedIndex(2));
            Assert.Equal(0, projected.GetText(out var text));
            Assert.Equal("Third", text);

            Assert.Equal(0, projected.SetSelectedIndex(1));
            Assert.Equal(0, projected.GetText(out text));
            Assert.Equal("Second", text);

            // Typing an item's text in the editable box selects it.
            Assert.Equal(0, projected.SetText("first"));
            Assert.Equal(0, projected.GetSelectedIndex(out var index));
            Assert.Equal(0, index);
        });
    }

    [Fact]
    public void Type_ahead_search_selects_the_item_whose_text_search_text_matches_the_prefix()
    {
        using var app = UnitTestApplication.Start(TestServices.StyledWindow);
        var factory = new AvnControlFactory();
        Assert.Equal(0, factory.CreateComboBox(out var projectedCombo));
        Assert.NotNull(projectedCombo);
        AddTextItems(factory, projectedCombo, withTextSearchText: true);
        var combo = Target<ComboBox>(projectedCombo);

        Through<IAvnComboBox>(projectedCombo, projected =>
        {
            Assert.Equal(0, projected.SetIsTextSearchEnabled(1));
            Assert.Equal(0, projected.SetSelectedIndex(0));
        });

        combo.RaiseEvent(new TextInputEventArgs { RoutedEvent = InputElement.TextInputEvent, Text = "th" });

        Through<IAvnComboBox>(projectedCombo, projected =>
        {
            Assert.Equal(0, projected.GetSelectedIndex(out var index));
            Assert.Equal(2, index);
        });
    }

    /// <summary>
    /// Adds one <see cref="ComboBoxItem"/> per label, with a <see cref="TextBlock"/> as its content.
    /// </summary>
    private static object[] AddTextItems(AvnControlFactory factory, object projectedCombo, bool withTextSearchText)
    {
        var items = new object[s_labels.Length];
        Through<IAvnComboBox>(projectedCombo, combo =>
        {
            Assert.Equal(0, combo.GetItems(out var list));
            Assert.NotNull(list);
            for (var i = 0; i < s_labels.Length; i++)
            {
                Assert.Equal(0, factory.CreateComboBoxItem(out var projectedItem));
                Assert.Equal(0, factory.CreateTextBlock(out var projectedText));
                Assert.NotNull(projectedItem);
                Assert.NotNull(projectedText);
                Assert.Equal(0, projectedText.SetText(s_labels[i]));
                Through<IAvnComboBoxItem>(projectedItem, item =>
                    Through<IAvnControl>(projectedText, text => Assert.Equal(0, item.SetContent(text))));
                Through<IAvnControl>(projectedItem, item => Assert.Equal(0, list.Add(item)));
                items[i] = projectedItem;
            }
        });
        if (withTextSearchText)
            SetTextSearchText(factory, items);
        return items;
    }

    private static void SetTextSearchText(AvnControlFactory factory, object[] items)
    {
        Assert.Equal(0, factory.GetTextSearchStatics(out var projectedStatics));
        Assert.NotNull(projectedStatics);
        Through<IAvnTextSearchStatics>(projectedStatics, statics =>
        {
            for (var i = 0; i < items.Length; i++)
            {
                var label = s_labels[i];
                Through<IAvnControl>(items[i], target => Assert.Equal(0, statics.SetText(target, label)));
            }
        });
    }

    private static void Through<T>(object wrapper, Action<T> body) where T : class
    {
        var unknown = s_wrappers.GetOrCreateComInterfaceForObject(wrapper, CreateComInterfaceFlags.None);
        Assert.NotEqual(0, unknown);
        try
        {
            body((T)s_wrappers.GetOrCreateObjectForComInstance(unknown, CreateObjectFlags.None));
        }
        finally
        {
            Marshal.Release(unknown);
        }
    }

    private static T Target<T>(object wrapper) where T : AvaloniaObject =>
        Assert.IsType<T>(wrapper.GetType()
            .GetProperty("_value", BindingFlags.Instance | BindingFlags.NonPublic)!
            .GetValue(wrapper));
}
