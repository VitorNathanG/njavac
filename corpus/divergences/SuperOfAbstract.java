interface D { default void m() {} }
abstract class Y { public abstract void m(); }
abstract class X extends Y implements D {}
class SuperOfAbstract extends X {
    public void m() { super.m(); } // error: NJS0001
    public static void main(String[] args) { new SuperOfAbstract().m(); }
}
