package p;

interface I {
    Object m();
}

public class X extends q.B implements I { // error: NJS1001
}
