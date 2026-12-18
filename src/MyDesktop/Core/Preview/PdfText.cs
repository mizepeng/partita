using System.Diagnostics;
using System.Text;

namespace MyDesktop.Core;

/// <summary>
/// 一页的文字层：字符按内容流顺序排列，推断出的空格和换行也在其中。
/// Boxes 每个字符四个值（左、上、右、下），按页面显示方向（已计入旋转）归一化到 0～1。
/// </summary>
internal sealed record PdfPageText(string Text, float[] Boxes, bool Complete);

/// <summary>
/// 解释页面内容流，抽取文字及其位置。只关心文字相关的操作符，图形、颜色、裁剪一概忽略。
/// 与系统渲染器各自解析同一份文件，页码以页面树顺序为准，页数对不上时调用方不提供文字。
/// </summary>
internal sealed partial class PdfText
{
	public const int MaxPageText = 200000;
	const int MaxDepth = 12;

	readonly struct Matrix(double a, double b, double c, double d, double e, double f)
	{
		public static readonly Matrix Identity = new(1, 0, 0, 1, 0, 0);
		public readonly double A = a, B = b, C = c, D = d, E = e, F = f;

		// 先做本矩阵，再做 next（行向量约定，与 PDF 规范一致）。
		public Matrix Then(Matrix next) => new(
				A * next.A + B * next.C, A * next.B + B * next.D,
				C * next.A + D * next.C, C * next.B + D * next.D,
				E * next.A + F * next.C + next.E, E * next.B + F * next.D + next.F);

		public (double X, double Y) Apply(double x, double y) => (A * x + C * y + E, B * x + D * y + F);

		public bool Finite => double.IsFinite(A) && double.IsFinite(B) && double.IsFinite(C) && double.IsFinite(D) && double.IsFinite(E) && double.IsFinite(F);
	}

	struct State
	{
		public Matrix Ctm;
		public double CharSpace;
		public double WordSpace;
		public double Scale;
		public double Leading;
		public double Size;
		public double Rise;
		public PdfFont? Font;
	}

	// 上一个字形的基线起点、终点和字号方向的长度（用户空间），用来推断空格和换行。
	record struct Glyph(double X0, double Y0, double X1, double Y1, double DirX, double DirY, double Em, bool Cjk);

	readonly PdfFile _file;
	readonly PdfPage _page;
	readonly long _deadline;
	readonly StringBuilder _text = new();
	readonly List<float> _boxes = [];
	readonly Stack<State> _saved = new();
	readonly HashSet<PdfStream> _forms = new(ReferenceEqualityComparer.Instance);
	readonly List<(int Start, string? Actual)> _marked = [];
	State _state;
	Matrix _tm = Matrix.Identity;
	Matrix _tlm = Matrix.Identity;
	Glyph? _last;
	int _operators;
	bool _stopped;

	PdfText(PdfFile file, PdfPage page, long deadline)
	{
		_file = file;
		_page = page;
		_deadline = deadline;
		_state = new State { Ctm = Matrix.Identity, Scale = 1 };
	}

	/// <summary>
	/// 抽取一页文字。deadline 是 Stopwatch 时间戳，到时停下并标记为不完整。
	/// </summary>
	public static PdfPageText Read(PdfFile file, int index, long deadline)
	{
		if (file.Locked || (uint)index >= file.Pages.Count)
		{
			return new PdfPageText("", [], true);
		}
		var reader = new PdfText(file, file.Pages[index], deadline);
		try
		{
			reader.Run(reader.PageContent(), file.Pages[index].Resources, 0);
		}
		catch (Exception e) when (e is not OutOfMemoryException)
		{
			// 损坏的文件读到哪算哪，已经抽出的文字照样给出。
			reader._stopped = true;
		}
		return new PdfPageText(reader._text.ToString(), reader._boxes.ToArray(), !reader._stopped);
	}

	byte[] PageContent()
	{
		var contents = _file.Resolve(_page.Dict.Get("Contents"));
		if (contents is PdfStream single)
		{
			return _file.Decode(single);
		}
		if (contents is not PdfArray parts)
		{
			return [];
		}
		// 多段内容流按顺序拼接，中间补空白，防止前一段末尾的记号和后一段开头的连在一起。
		var all = new MemoryStream();
		foreach (var part in parts)
		{
			if (_file.Resolve(part) is PdfStream stream)
			{
				all.Write(_file.Decode(stream));
				all.WriteByte((byte)'\n');
			}
		}
		return all.ToArray();
	}

	void Run(byte[] content, PdfDict? resources, int depth)
	{
		var lexer = new PdfLexer(content, 0, content.Length);
		var operands = new List<object?>();
		while (!_stopped)
		{
			var token = lexer.ReadToken();
			if (token == PdfLexer.End)
			{
				return;
			}
			if (token is not string keyword || keyword is "true" or "false" or "null")
			{
				operands.Add(lexer.Complete(token, false, 0));
				// 损坏的内容流可能堆积大量操作数，只保留最近的。
				if (operands.Count > 1024)
				{
					operands.RemoveRange(0, 512);
				}
				continue;
			}
			if ((++_operators & 255) == 0 && Stopwatch.GetTimestamp() > _deadline)
			{
				_stopped = true;
				return;
			}
			if (keyword == "BI")
			{
				SkipInlineImage(lexer, content);
			}
			else
			{
				Execute(keyword, operands, resources, depth);
			}
			operands.Clear();
		}
	}

	// 内联图像的数据是二进制，按「空白 EI 空白」找结尾，不交给词法分析。
	static void SkipInlineImage(PdfLexer lexer, byte[] content)
	{
		while (lexer.ReadToken() is var token && token != PdfLexer.End && token is not "ID")
		{
		}
		int at = lexer.Position + 1;
		while (at + 1 < content.Length)
		{
			if (content[at] == 'E' && content[at + 1] == 'I' && PdfLexer.IsWhite(content[at - 1])
					&& (at + 2 >= content.Length || PdfLexer.IsWhite(content[at + 2]) || PdfLexer.IsDelimiter(content[at + 2])))
			{
				lexer.Position = at + 2;
				return;
			}
			at++;
		}
		lexer.Position = content.Length;
	}

	static double Num(List<object?> operands, int index) =>
			index < operands.Count && operands[index] is double value && double.IsFinite(value) ? value : 0;

	// 操作数从末尾往前数，个数不足时缺的按 0 处理。
	static double Arg(List<object?> operands, int count, int index) => Num(operands, operands.Count - count + index);

	void Execute(string op, List<object?> operands, PdfDict? resources, int depth)
	{
		switch (op)
		{
			case "q":
				if (_saved.Count < 256)
				{
					_saved.Push(_state);
				}
				break;
			case "Q":
				if (_saved.Count > 0)
				{
					_state = _saved.Pop();
				}
				break;
			case "cm":
				var cm = new Matrix(Arg(operands, 6, 0), Arg(operands, 6, 1), Arg(operands, 6, 2), Arg(operands, 6, 3), Arg(operands, 6, 4), Arg(operands, 6, 5));
				var ctm = cm.Then(_state.Ctm);
				if (ctm.Finite)
				{
					_state.Ctm = ctm;
				}
				break;
			case "BT":
				_tm = _tlm = Matrix.Identity;
				break;
			case "Tc":
				_state.CharSpace = Arg(operands, 1, 0);
				break;
			case "Tw":
				_state.WordSpace = Arg(operands, 1, 0);
				break;
			case "Tz":
				_state.Scale = Arg(operands, 1, 0) / 100;
				break;
			case "TL":
				_state.Leading = Arg(operands, 1, 0);
				break;
			case "Ts":
				_state.Rise = Arg(operands, 1, 0);
				break;
			case "Tf":
				_state.Size = Arg(operands, 1, 0);
				if (operands.Count >= 2 && operands[^2] is PdfName name)
				{
					_state.Font = Font(_file.Dict(_file.Dict(resources?.Get("Font"))?.Get(name.Value)));
				}
				break;
			case "gs":
				if (operands.Count >= 1 && operands[^1] is PdfName state
						&& _file.Array(_file.Dict(_file.Dict(resources?.Get("ExtGState"))?.Get(state.Value))?.Get("Font")) is { Count: 2 } setting)
				{
					_state.Font = Font(_file.Dict(setting[0]));
					_state.Size = _file.Number(setting[1]) ?? _state.Size;
				}
				break;
			case "Td":
				MoveLine(Arg(operands, 2, 0), Arg(operands, 2, 1));
				break;
			case "TD":
				_state.Leading = -Arg(operands, 2, 1);
				MoveLine(Arg(operands, 2, 0), Arg(operands, 2, 1));
				break;
			case "Tm":
				var tm = new Matrix(Arg(operands, 6, 0), Arg(operands, 6, 1), Arg(operands, 6, 2), Arg(operands, 6, 3), Arg(operands, 6, 4), Arg(operands, 6, 5));
				if (tm.Finite)
				{
					_tm = _tlm = tm;
				}
				break;
			case "T*":
				MoveLine(0, -_state.Leading);
				break;
			case "Tj":
				if (operands.Count >= 1 && operands[^1] is PdfString shown)
				{
					Show(shown.Bytes);
				}
				break;
			case "'":
				MoveLine(0, -_state.Leading);
				if (operands.Count >= 1 && operands[^1] is PdfString line)
				{
					Show(line.Bytes);
				}
				break;
			case "\"":
				if (operands.Count >= 3)
				{
					_state.WordSpace = Arg(operands, 3, 0);
					_state.CharSpace = Arg(operands, 3, 1);
				}
				MoveLine(0, -_state.Leading);
				if (operands.Count >= 1 && operands[^1] is PdfString quoted)
				{
					Show(quoted.Bytes);
				}
				break;
			case "TJ":
				if (operands.Count >= 1 && operands[^1] is PdfArray parts)
				{
					foreach (var part in parts)
					{
						if (part is PdfString piece)
						{
							Show(piece.Bytes);
						}
						else if (part is double adjust && double.IsFinite(adjust))
						{
							Advance(-adjust / 1000 * _state.Size);
						}
					}
				}
				break;
			case "Do":
				if (operands.Count >= 1 && operands[^1] is PdfName form)
				{
					RunForm(_file.Resolve(_file.Dict(resources?.Get("XObject"))?.Get(form.Value)) as PdfStream, resources, depth);
				}
				break;
			case "BMC":
				_marked.Add((_text.Length, null));
				break;
			case "BDC":
				var properties = operands.Count >= 1 ? operands[^1] switch
				{
					PdfDict inline => inline,
					PdfName named => _file.Dict(_file.Dict(resources?.Get("Properties"))?.Get(named.Value)),
					_ => null,
				} : null;
				string? actual = _file.Resolve(properties?.Get("ActualText")) is PdfString replacement ? TextString(replacement.Bytes) : null;
				_marked.Add((_text.Length, actual));
				break;
			case "EMC":
				if (_marked.Count > 0)
				{
					var (start, replace) = _marked[^1];
					_marked.RemoveAt(_marked.Count - 1);
					// 外层已有替换文字时，内层的替换随外层一起被覆盖，不必单独处理。
					if (replace != null && !_marked.Any(m => m.Actual != null))
					{
						Replace(start, replace);
					}
				}
				break;
		}
	}

	PdfFont? Font(PdfDict? dict)
	{
		if (dict == null)
		{
			return null;
		}
		if (!_file.Fonts.TryGetValue(dict, out var font))
		{
			font = PdfFont.Load(_file, dict);
			_file.Fonts[dict] = font;
		}
		return font;
	}

	void RunForm(PdfStream? form, PdfDict? resources, int depth)
	{
		if (form == null || depth >= MaxDepth || _file.Name(form.Dict.Get("Subtype")) != "Form" || !_forms.Add(form))
		{
			return;
		}
		var saved = _state;
		var savedTm = _tm;
		var savedTlm = _tlm;
		int savedStack = _saved.Count;
		try
		{
			if (_file.Array(form.Dict.Get("Matrix")) is { Count: 6 } values && values.Select(_file.Number).ToArray() is var m && m.All(v => v != null))
			{
				var matrix = new Matrix(m[0]!.Value, m[1]!.Value, m[2]!.Value, m[3]!.Value, m[4]!.Value, m[5]!.Value).Then(_state.Ctm);
				if (matrix.Finite)
				{
					_state.Ctm = matrix;
				}
			}
			Run(_file.Decode(form), _file.Dict(form.Dict.Get("Resources")) ?? resources, depth + 1);
		}
		finally
		{
			_forms.Remove(form);
			while (_saved.Count > savedStack)
			{
				_saved.Pop();
			}
			_state = saved;
			_tm = savedTm;
			_tlm = savedTlm;
		}
	}

	void MoveLine(double x, double y)
	{
		_tlm = new Matrix(1, 0, 0, 1, x, y).Then(_tlm);
		_tm = _tlm;
	}

	// TJ 里的调整量：横排沿 x 移动并计入水平缩放，竖排沿 y 移动。distance 已乘过字号。
	void Advance(double distance)
	{
		_tm = _state.Font?.Vertical == true
				? new Matrix(1, 0, 0, 1, 0, distance).Then(_tm)
				: new Matrix(1, 0, 0, 1, distance * _state.Scale, 0).Then(_tm);
	}

	void Show(byte[] bytes)
	{
		var font = _state.Font;
		if (font == null || bytes.Length == 0)
		{
			return;
		}
		double size = _state.Size;
		double scale = _state.Scale;
		foreach (var (code, start, length) in font.Split(bytes))
		{
			var raw = bytes.AsSpan(start, length);
			string? text = font.Text(code, raw);
			double width = font.Width(code, text);
			double spacing = _state.CharSpace + (length == 1 && code == 32 ? _state.WordSpace : 0);
			var trm = new Matrix(size * scale, 0, 0, size, 0, _state.Rise).Then(_tm).Then(_state.Ctm);
			if (font.Vertical)
			{
				double advance = font.VerticalAdvance;
				Emit(text, trm, -width / 2, advance, width / 2, 0, true);
				_tm = new Matrix(1, 0, 0, 1, 0, advance * size + spacing).Then(_tm);
			}
			else
			{
				Emit(text, trm, 0, font.Descent, width, font.Ascent, false);
				_tm = new Matrix(1, 0, 0, 1, (width * size + spacing) * scale, 0).Then(_tm);
			}
			if (_text.Length >= MaxPageText)
			{
				_stopped = true;
				return;
			}
		}
	}

	/// <summary>
	/// 输出一个字形对应的文字。(x0, y0)～(x1, y1) 是字形在字形空间里的范围，横排的基线在 y = 0，竖排的中线在 x = 0。
	/// </summary>
	void Emit(string? text, Matrix trm, double x0, double y0, double x1, double y1, bool vertical)
	{
		if (string.IsNullOrEmpty(text) || !trm.Finite)
		{
			return;
		}
		var a = trm.Apply(x0, y0);
		var b = trm.Apply(x1, y0);
		var c = trm.Apply(x0, y1);
		var d = trm.Apply(x1, y1);
		var box = Normalize([a, b, c, d]);
		// 完全在页面之外的字（被裁掉或藏在页外）不输出。
		if (box.Right < 0 || box.Left > 1 || box.Bottom < 0 || box.Top > 1)
		{
			return;
		}
		var origin = trm.Apply(0, 0);
		var end = vertical ? trm.Apply(0, y0) : trm.Apply(x1, 0);
		double em = vertical ? Math.Sqrt(trm.A * trm.A + trm.B * trm.B) : Math.Sqrt(trm.C * trm.C + trm.D * trm.D);
		double dirX = vertical ? -trm.C : trm.A;
		double dirY = vertical ? -trm.D : trm.B;
		double length = Math.Sqrt(dirX * dirX + dirY * dirY);
		if (length < 1e-9 || em < 1e-9)
		{
			return;
		}
		dirX /= length;
		dirY /= length;
		bool cjk = IsCjk(text[0]);
		if (_last is { } last && _text.Length > 0)
		{
			int before = _text.Length;
			Separate(last, origin.X, origin.Y, dirX, dirY, cjk, box);
			// 推断出的分隔符属于标记内容之前，ActualText 只替换标记里的字形。
			for (int i = 0; i < _marked.Count; i++)
			{
				if (_marked[i].Start == before && _text.Length > before)
				{
					_marked[i] = (_text.Length, _marked[i].Actual);
				}
			}
		}
		Append(text, box);
		_last = new Glyph(origin.X, origin.Y, end.X, end.Y, dirX, dirY, em, IsCjk(text[^1]));
	}

	// 与上一个字形比较：换了行或方向就补换行，同一行里隔得远就补空格。
	void Separate(Glyph last, double x, double y, double dirX, double dirY, bool cjk, (float Left, float Top, float Right, float Bottom) box)
	{
		double dx = x - last.X1;
		double dy = y - last.Y1;
		double along = dx * last.DirX + dy * last.DirY;
		double across = last.DirX * dy - last.DirY * dx;
		double em = last.Em;
		bool turned = last.DirX * dirX + last.DirY * dirY < 0.95;
		char previous = _text[^1];
		// 浏览器打印的竖排文字是横排字形逐个往下摆：起点和上一个字对齐、下移约一个字高，算同一列，不补换行。
		double fromX = x - last.X0;
		double fromY = y - last.Y0;
		double down = last.DirX * fromY - last.DirY * fromX;
		if (!turned && last.Cjk && cjk && Math.Abs(fromX * last.DirX + fromY * last.DirY) < 0.3 * em && down < -0.5 * em && down > -1.8 * em)
		{
			return;
		}
		if (turned || Math.Abs(across) > 0.6 * em || along < -2 * em)
		{
			if (previous != '\n')
			{
				int at = _boxes.Count - 4;
				AppendChar('\n', _boxes[at + 2], _boxes[at + 1], _boxes[at + 2], _boxes[at + 3]);
			}
			return;
		}
		double gap = last.Cjk && cjk ? 0.5 : 0.12;
		if (along > gap * em && !char.IsWhiteSpace(previous))
		{
			int at = _boxes.Count - 4;
			float right = Math.Max(_boxes[at + 2], box.Left);
			AppendChar(' ', _boxes[at + 2], _boxes[at + 1], right, _boxes[at + 3]);
		}
	}

	static bool IsCjk(char c) => c is >= '\u2E80' and <= '\u9FFF' or >= '\uAC00' and <= '\uD7AF' or >= '\uF900' and <= '\uFAFF' or >= '\uFF00' and <= '\uFFEF';

	(float Left, float Top, float Right, float Bottom) Normalize(ReadOnlySpan<(double X, double Y)> points)
	{
		var box = _page.Box;
		double width = box[2] - box[0];
		double height = box[3] - box[1];
		double left = double.MaxValue, top = double.MaxValue, right = double.MinValue, bottom = double.MinValue;
		foreach (var (x, y) in points)
		{
			double u = (x - box[0]) / width;
			double v = (box[3] - y) / height;
			(u, v) = _page.Rotate switch
			{
				90 => (1 - v, u),
				180 => (1 - u, 1 - v),
				270 => (v, 1 - u),
				_ => (u, v),
			};
			left = Math.Min(left, u);
			top = Math.Min(top, v);
			right = Math.Max(right, u);
			bottom = Math.Max(bottom, v);
		}
		return ((float)left, (float)top, (float)right, (float)bottom);
	}

	// 一个字形对应多个字符（连字、ActualText）时，按书写方向平分字形的范围。
	void Append(string text, (float Left, float Top, float Right, float Bottom) box)
	{
		int count = text.Length;
		bool across = box.Right - box.Left >= box.Bottom - box.Top || count == 1;
		for (int i = 0; i < count; i++)
		{
			char c = text[i];
			// 控制字符只保留换行和制表符；其他的会让复制出的文字出现乱码。
			if (c < ' ' && c is not ('\n' or '\t'))
			{
				continue;
			}
			if (across)
			{
				float step = (box.Right - box.Left) / count;
				AppendChar(c, box.Left + step * i, box.Top, box.Left + step * (i + 1), box.Bottom);
			}
			else
			{
				float step = (box.Bottom - box.Top) / count;
				AppendChar(c, box.Left, box.Top + step * i, box.Right, box.Top + step * (i + 1));
			}
		}
	}

	void AppendChar(char c, float left, float top, float right, float bottom)
	{
		_text.Append(c);
		_boxes.Add(Math.Clamp(left, 0, 1));
		_boxes.Add(Math.Clamp(top, 0, 1));
		_boxes.Add(Math.Clamp(right, 0, 1));
		_boxes.Add(Math.Clamp(bottom, 0, 1));
	}

	// ActualText 替换标记内容里的字形，位置取这些字形的外接矩形。
	void Replace(int start, string actual)
	{
		if (start >= _text.Length)
		{
			return;
		}
		float left = 1, top = 1, right = 0, bottom = 0;
		for (int i = start; i < _text.Length; i++)
		{
			left = Math.Min(left, _boxes[4 * i]);
			top = Math.Min(top, _boxes[4 * i + 1]);
			right = Math.Max(right, _boxes[4 * i + 2]);
			bottom = Math.Max(bottom, _boxes[4 * i + 3]);
		}
		_text.Length = start;
		_boxes.RemoveRange(4 * start, _boxes.Count - 4 * start);
		Append(actual, (left, top, Math.Max(left, right), Math.Max(top, bottom)));
	}

	/// <summary>
	/// PDF 文本字符串：带 BOM 的 UTF-16BE 或 UTF-8，否则按 PDFDocEncoding（与 Latin-1 基本一致）。
	/// </summary>
	public static string TextString(byte[] bytes)
	{
		if (bytes is [0xFE, 0xFF, ..])
		{
			return Encoding.BigEndianUnicode.GetString(bytes, 2, (bytes.Length - 2) / 2 * 2);
		}
		if (bytes is [0xEF, 0xBB, 0xBF, ..])
		{
			return Encoding.UTF8.GetString(bytes, 3, bytes.Length - 3);
		}
		return Encoding.Latin1.GetString(bytes);
	}
}
