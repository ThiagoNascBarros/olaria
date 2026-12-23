// Source of Loja.dll: `dotnet build` with no debug information, deterministic.
using System;
using System.Collections.Generic;

namespace Loja;

/// <summary>Uma venda da loja.</summary>
public class Venda<T> : Documento, IComparable<Venda<T>> where T : class
{
    public const int Maximo = 3;
    public static readonly string Nome = "a";
    protected internal decimal? desconto;
    private int escondido;
    /// <summary>Cria a venda com o <paramref name="cliente"/>.</summary>
    public Venda(string cliente) { escondido = cliente.Length; }
    public decimal Total { get; protected set; }
    public T this[int indice] => default!;
    public event EventHandler<int>? Mudou;
    /// <summary>Soma um valor a <see cref="Total"/>.</summary>
    public virtual int Somar<U>(ref decimal valor, out U saida, List<T?[]> itens, params int[] vezes) { saida = default!; Mudou?.Invoke(this, escondido); return 0; }
    public override string ToString() => "";
    public static Venda<T> operator +(Venda<T> a, Venda<T> b) => a;
    public static implicit operator int(Venda<T> a) => 1;
    public int CompareTo(Venda<T>? outra) => 0;
    public unsafe void Dicionario(Dictionary<string, (int, long)> mapa, in Guid id, nint* ponteiro, object? nada = null) { }
    public enum Situacao : byte { Aberta = 1, Fechada = 2 }
    protected override void Fechar() { }
    private class Escondida { }
}

public abstract class Documento { protected abstract void Fechar(); internal void Interno() { } }
public interface IRepositorio { int Contar(); }
public static class Extensoes { public static string Curto(this string texto) => texto; }
public readonly struct Ponto { public readonly int X; }
public delegate bool Aviso(string texto, int vezes);
internal class Interna { }
