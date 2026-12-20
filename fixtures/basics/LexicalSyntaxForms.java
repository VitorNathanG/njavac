/* Leading block comment trivia */
public/**/class/**/LexicalSyntaxForms
{
	public/**/static/**/void/**/main(String[]/**/argv$)
	{
		int/**/x/**/=/**/1;
		int _local$ = 8 /*a*/ / /*b*/ 2;
		int $slot = 0X1_0 + 0B1010 + 0b1101 + 0777;
		int item_ = 0xFFFFFFFF;
		int n2_ = 0x8000_0000;
		long l0 = 0xFFFFFFFF_FFFFFFFFL;
		long l1 = 0777l + 0X1_0l + 0B1010l;
		float f1 = .5F;
		float f2 = 1.f + 2.F + 1.25e+2F + 1_0.0E-1f;
		double d1 = .25d + .125D + .5 + 3.d + 4.D + 5.;
		double d2 = 2.5e-1d + 6_4E+1 + 1_2.3_4d;
		if (x > 0) _local$ += 3;
		else _local$ += 9;
		if (x < 0) _local$ += 10;
		else if (x == 1) _local$ += 20;
		else _local$ += 30;
		if (x > 0) {} else {}
		if (x < 0) {} else {}
		System.out.println(x);
		System.out.println(_local$);
		System.out.println($slot);
		System.out.println(item_);
		System.out.println(n2_);
		System.out.println(l0);
		System.out.println(l1);
		System.out.println(f1);
		System.out.println(f2);
		System.out.println(d1);
		System.out.println(d2);
		char cTab = '\t';
		char cBs = '\\';
		char cNul = '\0';
		char cCr = '\r';
		char cBsp = '\b';
		char cFf = '\f';
		char cSp = '\s';
		char cDq = '\"';
		char cO1 = '\1';
		char cO7 = '\7';
		char cO40 = '\40';
		char cO101 = '\101';
		char cO377 = '\377';
		char cU1 = '\uuuu0041';
		char cU2 = '\uu20ac';
		System.out.println((int) cTab);
		System.out.println((int) cBs);
		System.out.println((int) cNul);
		System.out.println((int) cCr);
		System.out.println((int) cBsp);
		System.out.println((int) cFf);
		System.out.println((int) cSp);
		System.out.println((int) cDq);
		System.out.println((int) cO1);
		System.out.println((int) cO7);
		System.out.println((int) cO40);
		System.out.println((int) cO101);
		System.out.println((int) cO377);
		System.out.println((int) cU1);
		System.out.println((int) cU2);
		System.out.println("");
		System.out.println("\t");
		System.out.println("\\");
		System.out.println("\0");
		System.out.println("\"");
		System.out.println("\n\r\b\f\s\'");
		System.out.println("\1\40\141\377");
		System.out.println("\400");
		System.out.println("\uuuu0041\uuu00a9\uu03a9\u20ac");
		System.out.println(((("nested"))));
	}
}
