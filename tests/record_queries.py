"""Differential checks against small lists. Failure messages include the exact expression."""
import json
import math
import operator
import random
from datetime import date

OPS = ("=", "<>", "<", ">", "<=", ">=", "in", "not in", "between", "is null", "not null",
       "includes", "starts with", "ends with", "not includes", "not starts with", "not ends with", "search")
NEGATIVE = {"<>":"=", "not in":"in", "is null":"not null", "not includes":"includes",
            "not starts with":"starts with", "not ends with":"ends with"}
NUMBERS = ("id", "points", "doubleId", "rank", "amount")
TEXT = ("label", "tag")
FIELDS = NUMBERS + TEXT + ("day",)
MANY = ("amount", "tag")
SEED = 73019

def field(name):
    path = "relationships.lines." if name in MANY else "relationships.zone." if name == "rank" else ""
    return f"'recordType!FLT Parcel.{path}fields.{name}'"

def literal(v):
    if isinstance(v, list): return "{" + ",".join(map(literal,v)) + "}"
    if isinstance(v, date): return f"date({v.year},{v.month},{v.day})"
    return json.dumps(v,ensure_ascii=False)

def matches(x, op, v):
    # Ordinary SQL comparisons preserve unknown through nested expressions.
    if op == "not null": return x is not None
    if op == "is null": return x is None
    if op == "<>": return x != v
    if op == "not in": return x not in v
    if x is None: return None
    if op in NEGATIVE: return not matches(x, NEGATIVE[op], v)
    if op == "in": return x in v
    if op == "between": return v[0] <= x <= v[1]
    if op in ("includes","search"): return v.lower() in x.lower()
    if op == "starts with": return x.lower().startswith(v.lower())
    if op == "ends with": return x.lower().endswith(v.lower())
    return {"=":operator.eq, "<":operator.lt, ">":operator.gt, "<=":operator.le, ">=":operator.ge}[op](x,v)

def condition(rng, op):
    k = rng.choice(TEXT if op in OPS[11:] else NUMBERS+("day",) if op in ("<",">","<=",">=","between") else FIELDS)
    pool = (["a","%","_","青","A_","a%b"] if k in TEXT else
            [date(2030,1,d) for d in (1,2,3)] if k=="day" else [-1,0,1,2,3,5,8])
    v = rng.choice(pool)
    if op in ("is null","not null"): v = None
    if op in ("in","not in","between"): v = sorted(rng.sample(pool,2))
    def test(row):
        if k not in MANY: return matches(row[k],op,v)
        if op in NEGATIVE: return not any(matches(x,NEGATIVE[op],v) for x in row[k])
        return any(matches(x,op,v) for x in row[k])
    return f'a!queryFilter({field(k)},"{op}",{literal(v)})', test

def filters(rng, op, depth):
    expr, test = condition(rng,op)
    if not depth: return expr,test
    other, sub = filters(rng,rng.choice(OPS),depth-1)
    logic = rng.choice(["AND","OR","NAND"])
    def both(row):
        pair = [test(row),sub(row)]
        if logic=="OR": return True if True in pair else None if None in pair else False
        if False in pair: return logic=="NAND"
        return None if None in pair else logic=="AND"
    arg = f"filters:{{{expr},{other}}}" if depth==1 else f"filters:{expr},logicalExpressions:{other}"
    return f'a!queryLogicalExpression(operator:"{logic}",{arg})',both

def aggregate(rows, key, measure, fun, positive):
    groups = {}
    for r in rows:
        for i,g in enumerate((r[key] or [None]) if key in MANY else [r[key]]):
            values = groups.setdefault(g,[])
            if key in MANY: values.extend(r[measure][i:i+1])
            elif measure in MANY: values.extend(r[measure])
            else: values.append(r[measure])
    result = []
    for g,values in groups.items():
        xs = [x for x in values if x is not None and (not positive or x>0)]
        if fun=="COUNT": value = len(xs)
        elif fun=="DISTINCT_COUNT": value = len(set(xs))
        elif not xs: value = None
        elif fun=="AVG": value = sum(xs)/len(xs)
        else: value = {"MIN":min,"MAX":max,"SUM":sum}[fun](xs)
        result.append(dict(bucket=g,score=value))
    return result

def fixture(adm, made, sql):
    key = dict(name="id",type="Integer",key=True)
    def make(name, *cols):
        return made("FLT "+name,"flt_"+name.lower(),[key]+[dict(name=k,type=t) for k,t in cols])
    zone = make("Zone",("rank","Integer"))
    line = make("Line",("parcel","Integer"),("tag","Text"),("amount","Integer"))
    parcel = make("Parcel",("area","Integer"),("points","Integer"),("label","Text"),("day","Date"))
    def update(obj, **lists):
        path = "/suite/api/studio/objects/"+obj["uuid"]
        c,r = adm("PUT",path,dict(version=adm("GET",path)[1]["version"],lists=lists))
        assert c==200,r
    def link(name,kind,obj,a,b):
        return {"name":name,"type":kind,"target":obj["uuid"],"from":parcel["data"]["fields"][a]["uuid"],
                "to":obj["data"]["fields"][b]["uuid"]}
    update(parcel, relationships=[link("zone","MANY_TO_ONE",zone,1,0),link("lines","ONE_TO_MANY",line,0,1)],
           fields=parcel["data"]["fields"]+[dict(name="doubleId",custom=True,type="Integer",
                expr=f'2 * rv!record[{field("id")}] + year(today()) - year(today())')],
           rowSecurity=[dict(everyone=True,expr=f'a!queryFilter({field("id")},"<>",3)')])
    update(line,rowSecurity=[dict(everyone=True,expr="""a!queryFilter('recordType!FLT Line.fields.id',"<>",2)""")])
    assert sql("""insert into appdata.flt_zone(id,rank) values (1,3),(2,1);
        insert into appdata.flt_line(id,parcel,tag,amount) values
        (1,1,'A_',2),(2,1,'青',5),(3,2,null,null),(4,2,'a%b',2),(5,3,'A_',2),(6,5,'青',-1),(7,5,'青',-1);
        insert into appdata.flt_parcel(id,area,points,label,day) values
        (1,2,2,'A_','2030-01-01'),(2,1,null,'a%b',null),(3,1,8,'青','2030-01-02'),
        (4,null,2,null,'2030-01-03'),(5,2,-1,'A_','2030-01-01'),(6,null,0,'青',null);
        analyze appdata.flt_zone, appdata.flt_line, appdata.flt_parcel""")

def parcels(restricted):
    rows = []
    for i,(rank,points,label,d,tags,amounts) in enumerate([
        (1,2,"A_",1,["A_","青"],[2,5]), (3,None,"a%b",None,[None,"a%b"],[None,2]),
        (3,8,"青",2,["A_"],[2]), (None,2,None,3,[],[]),
        (1,-1,"A_",1,["青","青"],[-1,-1]), (None,0,"青",None,[],[])],1):
        if restricted and i==3: continue
        if restricted and i==1: tags,amounts = tags[:1],amounts[:1]
        rows.append(dict(id=i,rank=rank,points=points,label=label,day=date(2030,1,d) if d else None,
                         doubleId=i*2,tag=tags,amount=amounts))
    return rows

def exercise(adm, dee, made, sql, check):
    fixture(adm,made,sql)
    rng = random.Random(SEED)
    def order(x): return (x is not None,x)
    for n,op in enumerate(OPS*6):
        expr,test = filters(rng,op,n//len(OPS)%3)
        start,size = rng.choice([1,1,2,4,9]),rng.choice([-1,1,3,8])
        if n < len(OPS)*2: start,size = 1,-1
        count,asc = rng.choice([True,True,False]),rng.choice([True,False])
        grouped = n//len(OPS)%2
        if grouped:
            key = rng.choice(("rank","points","doubleId","amount"))
            measure = "amount" if key in MANY else rng.choice(NUMBERS)
            fun = rng.choice(("COUNT","DISTINCT_COUNT","SUM","AVG","MIN","MAX"))
            positive = rng.choice([False,True])
            where = f',filters:a!queryFilter({field(measure)},">",0)' if positive else ""
            fields = f'''a!aggregationFields(groupings:a!grouping(field:{field(key)},alias:"bucket"),
                measures:a!measure(field:{field(measure)},function:"{fun}",alias:"score"{where}))'''
            sort = rng.choice(["bucket","score"])
            by = literal(sort)
        else:
            fields = "{"+",".join(map(field,FIELDS))+"}"
            sort = rng.choice(NUMBERS+("day",))
            by = field(sort)
        query = f"""a!queryRecordType(recordType:'recordType!FLT Parcel',fields:{fields},filters:{expr},
            pagingInfo:a!pagingInfo({start},{size},a!sortInfo({by},{literal(asc)})),fetchTotalCount:{literal(count)})"""
        for restricted,client in enumerate([adm,dee]):
            rows = [r for r in parcels(restricted) if test(r)]
            if grouped:
                rows = aggregate(rows,key,measure,fun,positive)
                rows.sort(key=lambda r:(r["bucket"] is None,r["bucket"]))
            def first(r):
                if sort not in MANY: return order(r[sort])
                return (min if asc else max)(map(order,r[sort]),default=order(None))
            rows.sort(key=first,reverse=not asc)
            page = rows[start-1:None if size==-1 else start-1+size]
            status,r = client("POST","/suite/api/studio/test",dict(expression=query))
            case = f"seed {SEED}, case {n}, restricted {restricted}: {query}"
            assert status==200,(case,r)
            result = r["value"]
            assert (result["startIndex"],result["batchSize"])==(start,size),(case,result)
            assert result["identifiers"]==([] if grouped else [x["id"] for x in page]),(case,result,page)
            got = result["data"]
            if not grouped:
                got = [dict(id=x["id"],points=x["points"],label=x["label"],doubleId=x["doubleId"],
                            day=date.fromisoformat(x["day"]) if x["day"] else None,
                            rank=(x["zone"] or {}).get("rank"),tag=[y["tag"] for y in x["lines"]],
                            amount=[y["amount"] for y in x["lines"]]) for x in got]
            assert result["totalCount"]==(len(rows) if count else -1),(case,result,len(rows))
            assert len(got)==len(page),(case,got,page)
            for actual,want in zip(got,page):
                assert actual.keys()==want.keys() and all(
                    math.isclose(actual[k],v) if isinstance(v,float) and actual[k] is not None else actual[k]==v
                    for k,v in want.items()),(case,actual,want)
    check(f"{len(OPS)*12} seeded record queries match Python",True)
