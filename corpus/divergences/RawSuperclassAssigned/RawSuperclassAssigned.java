import rawassigned.Fields;

/** No assignment converts a type with type arguments through its raw superclass. */
public class RawSuperclassAssigned {
    void assign(Fields fields) {
        fields.values = Fields.mid(); // error: NJS0001
    }
}
